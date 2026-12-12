//! Searches we start on the network: each is recorded before it is sent, waits as `Queued` while
//! `soulseek.search.max_concurrent` others run, is followed while peers answer, its responses saved
//! as they come, and stored with every response it took once it ends. Searches that a stop left
//! running are ended at the next start with the responses they saved, and finished ones older than
//! `retention.search` are deleted every five minutes.
//!
//! [`Searches`] is the engine; it answers the API's search calls and the search topic's
//! snapshot, and tells the download engine what a download's search was for. A search of the
//! rooms we are in or of our buddies names, once it starts, the rooms or buddies it went to.

mod running;
pub(crate) mod store;
mod suspect;
mod wishlist;

use soulseek_client::soulseek_proto;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use api_types::live::LiveFrame;
use api_types::search::{
  Search, SearchListQuery, SearchOutcome, SearchRequest, SearchResponse, SearchScope,
  SearchScopeType, SearchState,
};
use async_trait::async_trait;
use cascade::Watcher;
use chrono::Utc;
use reseek_shares::lock;
use soulseek_client::{ErrorKind, search};
use soulseek_proto::SearchQuery;
use tokio::sync::{Semaphore, oneshot};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument, debug, info_span, warn};
use uuid::Uuid;

use crate::config::Options;
use crate::db::{Database, DbError, Location, shifted};
use crate::error::ServiceError;
use crate::live::Live;
use crate::network::Network;
use crate::services::{Canceled, SearchService};
use crate::state::StateOwner;
use crate::users::Directory;
use running::{NotRun, Running};

/// How long canceling or deleting a running search waits for it to end.
const ENDING: Duration = Duration::from_secs(5);

/// How long the stop waits for running searches to write how they ended.
const STOPPING: Duration = Duration::from_secs(5);

/// The answer to a search started while another start is under way.
const ONE_AT_A_TIME: &str =
  "Only one concurrent operation is permitted. Wait until the previous request completes";

/// The search engine.
pub struct Searches {
  this: Weak<Searches>,
  db: Database,
  network: Arc<Network>,
  /// where a responder's country is found, and our buddies
  users: Arc<Directory>,
  /// the rooms we are in
  state: StateOwner,
  live: Live,
  config: Watcher<Options>,
  /// held while a search starts; a second start meanwhile is refused
  starting: tokio::sync::Mutex<()>,
  /// one permit per search that may run at once, taken in the order the searches started
  slots: Arc<Semaphore>,
  /// canceled when the server session ends, which ends the searches waiting for a slot
  session: Mutex<CancellationToken>,
  running: Mutex<HashMap<Uuid, Arc<Running>>>,
  /// every search's task, so the stop waits for them
  tasks: TaskTracker,
  /// canceled by the stop, which ends a search's tries to write its end
  stopping: CancellationToken,
  /// the ids of the rows that cannot be read that were warned of this run
  unreadable: Mutex<HashSet<Option<String>>>,
}

fn internal(error: DbError) -> ServiceError {
  ServiceError::internal(error)
}

fn not_found(id: Uuid) -> ServiceError {
  ServiceError::not_found(format!("No search has the id {id}"))
}

/// `query` as it is sent: a term of one character matches too much to be sent, so it is left
/// out.
fn sendable(mut query: SearchQuery) -> SearchQuery {
  query.terms.retain(|term| term.chars().count() > 1);
  query
}

/// Refuses a search `text` with nothing to send: no text, only excluded terms, or only terms of
/// one character.
pub fn searchable(text: &str) -> Result<(), ServiceError> {
  if text.trim().is_empty() {
    return Err(ServiceError::bad_request(
      "The field SearchText cannot be null, empty or only whitespace",
    ));
  }
  let query = SearchQuery::parse(text);
  if query.terms.is_empty() {
    return Err(ServiceError::bad_request(
      "Search query must contain at least one non-exclusion term",
    ));
  }
  if sendable(query).terms.is_empty() {
    return Err(ServiceError::bad_request(
      "Search query must contain at least one non-exclusion term with length greater than 1",
    ));
  }
  Ok(())
}

/// The text a search for `text` sends: the terms in order, then the exclusions.
fn normalized(text: &str) -> String {
  sendable(SearchQuery::parse(text)).search_text()
}

/// Where the client sends a search with `scope`, whose subjects name the rooms or users.
fn client_scope(scope: &SearchScope) -> search::Scope {
  use search::Scope as To;
  match scope.scope_type {
    SearchScopeType::Network => To::Network,
    SearchScopeType::Wishlist => To::Wishlist,
    SearchScopeType::User | SearchScopeType::Buddies => To::Users(scope.subjects.clone()),
    SearchScopeType::Room | SearchScopeType::Rooms => To::Rooms(scope.subjects.clone()),
  }
}

/// The client's bound on a responder's queue for the API's `longest`: the client keeps a queue
/// as long as its bound, the API drops one as long as its own.
fn queue_bound(longest: Option<u32>) -> u32 {
  longest.map_or(u32::MAX, |longest| longest.saturating_sub(1))
}

/// The client's search for `request`, which waits `search_timeout` for another response.
fn options(
  search: search::Request,
  request: &SearchRequest,
  search_timeout: Duration,
) -> search::Request {
  search
    .idle_timeout(search_timeout)
    .response_limit(request.response_limit)
    .file_limit(request.file_limit)
    .filter_responses(request.filter_responses)
    .minimum_response_file_count(request.minimum_response_file_count)
    .maximum_peer_queue_length(queue_bound(request.maximum_peer_queue_length))
    .minimum_peer_upload_speed(request.minimum_peer_upload_speed)
    .remove_single_character_terms(true)
}

/// A stored blob that could not be read back.
fn unreadable(error: std::io::Error) -> rusqlite::Error {
  rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Blob, error.into())
}

impl Searches {
  /// Opens `search.db` in `location`; searches go out through `network`, their responders'
  /// countries and our buddies are found in `users`, the rooms we are in in `state`, and they
  /// are pushed to `live`.
  pub async fn open(
    location: &Location,
    network: Arc<Network>,
    users: Arc<Directory>,
    state: StateOwner,
    live: Live,
    config: Watcher<Options>,
  ) -> Result<Arc<Self>, DbError> {
    let db = Database::open(&store::SCHEMA, location).await?;
    // a restart applies a new bound
    let max_concurrent = config.current().values.soulseek.search.max_concurrent;
    Ok(Arc::new_cyclic(|this| Self {
      this: this.clone(),
      db,
      network,
      users,
      state,
      live,
      config,
      starting: tokio::sync::Mutex::new(()),
      slots: Arc::new(Semaphore::new(max_concurrent as usize)),
      session: Mutex::new(CancellationToken::new()),
      running: Mutex::new(HashMap::new()),
      tasks: TaskTracker::new(),
      stopping: CancellationToken::new(),
      unreadable: Mutex::new(HashSet::new()),
    }))
  }

  /// The server session ended: the searches waiting for a slot end with it, as the running ones
  /// do in the client.
  pub fn session_ended(&self) {
    std::mem::take(&mut *lock(&self.session)).cancel();
  }

  /// `search.db`.
  pub fn database(&self) -> &Database {
    &self.db
  }

  fn running(&self) -> MutexGuard<'_, HashMap<Uuid, Arc<Running>>> {
    lock(&self.running)
  }

  fn this(&self) -> Arc<Self> {
    self
      .this
      .upgrade()
      .expect("the engine is alive while a method runs on it")
  }

  /// Ends the searches the last run left running, before the client connects: each ends timed
  /// out with the responses it saved.
  pub async fn end_dangling(&self) {
    let now = Utc::now();
    match self
      .db
      .write(move |conn| store::end_dangling(conn, now))
      .await
    {
      Ok(0) => {}
      Ok(ended) => debug!(ended, "searches left running at the last stop ended"),
      Err(e) => warn!(error = %e, "searches left running at the last stop not ended"),
    }
  }

  /// Deletes the searches that ended longer ago than `retention.search`, pushing each.
  pub async fn prune(&self) -> Result<usize, DbError> {
    let Some(age) = self.config.current().values.retention.search else {
      return Ok(0);
    };
    // an age too long for chrono deletes nothing, as the earliest time stored bounds it
    let age = chrono::Duration::from_std(age).unwrap_or(chrono::Duration::MAX);
    let before = shifted(Utc::now(), -age);
    let pruned = self
      .db
      .write(move |conn| store::prune(conn, before))
      .await?;
    let count = pruned.len();
    for search in pruned {
      self.live.publish(LiveFrame::SearchDelete(search));
    }
    Ok(count)
  }

  /// Every search, oldest first, without responses: the search topic's snapshot.
  pub async fn snapshot(&self) -> Result<Vec<Search>, DbError> {
    self.listed(SearchListQuery::default()).await
  }

  /// The searches `query` asks for. A row that cannot be read is left out, warned of the first
  /// time this run, as the lists are read again every minute.
  async fn listed(&self, query: SearchListQuery) -> Result<Vec<Search>, DbError> {
    let (listed, unreadable) = self.db.read(move |conn| store::list(conn, &query)).await?;
    for row in unreadable {
      if lock(&self.unreadable).insert(row.id.clone()) {
        warn!(id = row.id.as_deref(), error = %row.error, "search not listed: its row cannot be read");
      } else {
        debug!(id = row.id.as_deref(), error = %row.error, "search not listed: its row cannot be read");
      }
    }
    Ok(listed)
  }

  /// What the search `id` searched for, when it is kept.
  pub async fn text_of(&self, id: Uuid) -> Result<Option<String>, DbError> {
    self.db.read(move |conn| store::text(conn, id)).await
  }

  /// Ends every running search as canceled at shutdown, before the client is stopped, and
  /// waits for each to write how it ended.
  pub async fn stop(&self) {
    self.stopping.cancel();
    for running in self.running().values() {
      running.canceled.store(true, Ordering::Relaxed);
      running.cancel.cancel();
    }
    self.tasks.close();
    if tokio::time::timeout(STOPPING, self.tasks.wait())
      .await
      .is_err()
    {
      warn!(
        running = self.tasks.len(),
        "searches still running at shutdown"
      );
    }
  }

  /// Writes a search the client refused before sending it as errored and pushes it.
  async fn refused(&self, mut record: Search) {
    record.state = SearchState::Completed(SearchOutcome::Errored);
    record.ended_at = Some(record.started_at);
    let written = record.clone();
    match self
      .db
      .write(move |conn| store::update(conn, &written))
      .await
    {
      Ok(_) => self.live.publish(LiveFrame::SearchUpdate(record)),
      Err(e) => warn!(error = %e, "refused search not written"),
    }
  }

  /// `scope` with the rooms or buddies a search with it goes to: every room we are in for a
  /// rooms scope that names none, and our buddies online now for a buddies scope, which names
  /// no one itself. A rooms scope that names a room we are not in is refused, and so is a scope
  /// that would reach no one.
  fn reached(&self, scope: &SearchScope) -> Result<SearchScope, ServiceError> {
    let subjects = match scope.scope_type {
      SearchScopeType::Rooms => {
        let joined = self.state.current().rooms.clone();
        if let Some(room) = scope.subjects.iter().find(|room| !joined.contains(room)) {
          return Err(ServiceError::bad_request(format!(
            "The room {room} is not joined"
          )));
        }
        if scope.subjects.is_empty() && joined.is_empty() {
          return Err(ServiceError::conflict(
            "No room is joined",
            Some("Join a room to search the rooms you are in".to_string()),
          ));
        }
        if scope.subjects.is_empty() {
          joined
        } else {
          scope.subjects.clone()
        }
      }
      SearchScopeType::Buddies => {
        if !scope.subjects.is_empty() {
          return Err(ServiceError::bad_request(
            "A buddies search names no one: it goes to every buddy online",
          ));
        }
        if self.users.buddy_names().is_empty() {
          return Err(ServiceError::conflict(
            "There are no buddies to search",
            None,
          ));
        }
        let online = self.users.buddies_online();
        if online.is_empty() {
          return Err(ServiceError::conflict("No buddy is online", None));
        }
        online
      }
      _ => return Ok(scope.clone()),
    };
    Ok(SearchScope {
      scope_type: scope.scope_type,
      subjects,
    })
  }

  /// The answer to a search the client refused with `error`.
  fn refusal(&self, error: NotRun) -> ServiceError {
    let logged_out = || {
      ServiceError::conflict(
        format!(
          "The server connection must be connected and logged in to perform a search \
           (currently: {})",
          self.network.client().state()
        ),
        None,
      )
    };
    match error {
      NotRun::LoggedOut(_) => logged_out(),
      NotRun::Client(error) => match error.kind() {
        ErrorKind::InvalidOperation => logged_out(),
        ErrorKind::InvalidArgument => ServiceError::bad_request(error.to_string()),
        _ => ServiceError::internal(error),
      },
      NotRun::Canceled => ServiceError::internal(error),
    }
  }
}

#[async_trait]
impl SearchService for Searches {
  async fn start(
    &self,
    request: SearchRequest,
    search_timeout: Duration,
  ) -> Result<Search, ServiceError> {
    let Ok(_starting) = self.starting.try_lock() else {
      return Err(ServiceError::too_many(ONE_AT_A_TIME));
    };
    let client = self.network.client().clone();
    let id = request.id.unwrap_or_else(Uuid::new_v4);
    let scope = self.reached(&request.scope)?;
    // reserved clear of the client's connection tickets, so the search can start with it
    let reserved = client.reserve_search_token();
    let record = Search {
      id,
      search_text: normalized(&request.search_text),
      token: reserved.token(),
      scope: scope.clone(),
      state: SearchState::Requested,
      started_at: Utc::now(),
      ended_at: None,
      response_count: 0,
      file_count: 0,
      locked_file_count: 0,
      response_bytes: 0,
      responses: None,
    };
    let written = record.clone();
    if !self
      .db
      .write(move |conn| store::insert(conn, &written))
      .await
      .map_err(internal)?
    {
      return Err(ServiceError::conflict(
        format!("A search with the id {id} already exists"),
        None,
      ));
    }
    self.live.publish(LiveFrame::SearchCreate(record.clone()));

    let (accepted, acceptance) = oneshot::channel();
    let running = Arc::new(Running::new(record.clone(), accepted));
    self.running().insert(id, running.clone());
    let scope = client_scope(&scope);
    let asked = match &scope {
      search::Scope::Users(users) => Some(users.clone()),
      _ => None,
    };
    // a named user can answer over a connection we opened, so only a search sent to everyone
    // says whether peers reach us
    let judges_reachability = asked.is_none();
    let network = self.network.clone();
    let text = record.search_text.clone();
    let (slots, session) = (self.slots.clone(), lock(&self.session).clone());
    let this = self.this();
    let span = info_span!("search", %id);
    self.tasks.spawn(
      async move {
        let taker = running.clone();
        let (live, users) = (this.live.clone(), this.users.clone());
        let search = async {
          if !client.state().is_logged_in() {
            return Err(NotRun::LoggedOut(format!(
              "Search for {text} needs a logged-in session"
            )));
          }
          running.queued();
          let _slot = tokio::select! {
            biased;
            () = running.cancel.cancelled() => return Err(NotRun::Canceled),
            () = session.cancelled() => return Err(NotRun::Canceled),
            slot = slots.acquire_owned() => slot.expect("the slots are never closed"),
          };
          let token = reserved.token();
          let _asking = asked.map(|users| network.user_search(token, users));
          let sent = client.search(text.clone()).scope(scope).token(reserved);
          let mut responses = options(sent, &request, search_timeout)
            .await
            .map_err(NotRun::Client)?;
          // the search is sent; the client says no more of its state until it ends
          running.state_changed(search::State::InProgress);
          loop {
            tokio::select! {
              biased;
              // dropping the responses cancels the search
              () = running.cancel.cancelled() => {
                return Ok(search::State::Completed(search::Outcome::Canceled));
              }
              response = responses.next() => match response {
                Some(response) => {
                  if judges_reachability {
                    network.search_answered(token);
                  }
                  taker.response_taken(response, &live, &users);
                }
                None => break,
              },
            }
          }
          Ok(responses.search().state)
        };
        this.follow(running.clone(), search).await;
        this.running().remove(&id);
      }
      .instrument(span),
    );

    match acceptance.await {
      Ok(Ok(())) => {
        let record = self
          .running()
          .get(&id)
          .map_or(record, |running| running.record());
        self.live.publish(LiveFrame::SearchUpdate(record.clone()));
        Ok(record)
      }
      Ok(Err(error)) => {
        debug!(%id, %error, "search refused by the client");
        self.refused(record).await;
        Err(self.refusal(error))
      }
      Err(_) => {
        // the task ended without the client saying either; it holds the sender until then
        self.refused(record).await;
        Err(ServiceError::internal("the search ended before it started"))
      }
    }
  }

  async fn list(&self, query: SearchListQuery) -> Result<Vec<Search>, ServiceError> {
    self.listed(query).await.map_err(internal)
  }

  async fn get(&self, id: Uuid, include_responses: bool) -> Result<Search, ServiceError> {
    let mut search = self
      .db
      .read(move |conn| store::get(conn, id))
      .await
      .map_err(internal)?
      .ok_or_else(|| not_found(id))?;
    if include_responses {
      search.responses = Some(self.responses(id).await?);
    }
    Ok(search)
  }

  async fn responses(&self, id: Uuid) -> Result<Vec<SearchResponse>, ServiceError> {
    // a search in the map has its responses in memory until its end is written with them
    let running = self.running().get(&id).map(|running| running.responses());
    if let Some(responses) = running {
      return Ok(Arc::unwrap_or_clone(responses));
    }
    self
      .db
      .read(move |conn| {
        let Some(stored) = store::responses(conn, id)? else {
          return Ok(None);
        };
        // a search whose end could not be written, or one whose responses were lost, has none
        // stored
        let responses = match stored {
          Some(blob) => store::decompress(&blob).map_err(unreadable)?,
          None => Vec::new(),
        };
        Ok(Some(responses))
      })
      .await
      .map_err(internal)?
      .ok_or_else(|| not_found(id))
  }

  async fn cancel(&self, id: Uuid) -> Result<Canceled, ServiceError> {
    let running = self.running().get(&id).cloned();
    if let Some(running) = running {
      let mut ended = running.ended.subscribe();
      if ended.borrow().is_some() {
        return Ok(Canceled::Already);
      }
      running.canceled.store(true, Ordering::Relaxed);
      running.cancel.cancel();
      // the client may have decided another end before it saw the cancel
      let canceled = Some(SearchState::Completed(SearchOutcome::Cancelled));
      return Ok(
        match tokio::time::timeout(ENDING, ended.wait_for(Option::is_some)).await {
          Ok(Ok(state)) if *state != canceled => Canceled::Already,
          Ok(_) => Canceled::Now,
          Err(_) => {
            debug!(%id, "search not ended yet by its cancel; it ends once the client sees it");
            Canceled::Now
          }
        },
      );
    }
    let exists = self
      .db
      .read(move |conn| store::exists(conn, id))
      .await
      .map_err(internal)?;
    if exists {
      Ok(Canceled::Already)
    } else {
      Err(not_found(id))
    }
  }

  async fn delete(&self, id: Uuid) -> Result<(), ServiceError> {
    let running = self.running().get(&id).cloned();
    if let Some(running) = running {
      running.canceled.store(true, Ordering::Relaxed);
      running.cancel.cancel();
      let mut done = running.done.subscribe();
      if tokio::time::timeout(ENDING, done.wait_for(|done| *done))
        .await
        .is_err()
      {
        warn!(%id, "search did not end in time; deleted while it runs");
      }
    }
    let deleted = self
      .db
      .write(move |conn| store::delete(conn, id))
      .await
      .map_err(internal)?
      .ok_or_else(|| not_found(id))?;
    match deleted {
      Ok(search) => self.live.publish(LiveFrame::SearchDelete(search)),
      // no list showed it, so no page waits to hear it went
      Err(error) => warn!(%id, %error, "search deleted whose row could not be read"),
    }
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testing::{TRUSTED, app, request};
  use serde_json::json;

  #[tokio::test]
  async fn a_search_refused_offline_is_kept_ended_and_its_id_stays_taken() {
    let app = app(TRUSTED, &[]).await;
    let id = "00000000-0000-4000-8000-0000000000aa";
    let start = || {
      request(
        "POST",
        "/api/v0/searches",
        Some(json!({ "id": id, "searchText": "pink  floyd -live" })),
      )
    };
    let refused = app.send(start()).await;
    assert_eq!(refused.status, 409, "Not logged in");
    assert!(
      refused.json()["error"]
        .as_str()
        .unwrap()
        .contains("must be connected and logged in")
    );
    let kept = app
      .send(request("GET", &format!("/api/v0/searches/{id}"), None))
      .await
      .json();
    assert_eq!(kept["state"], "Completed, Errored");
    assert_eq!(kept["searchText"], "pink floyd -live");
    assert_eq!(kept["endedAt"], kept["startedAt"]);
    assert_eq!(app.send(start()).await.status, 409, "the id is taken");

    let responses = app
      .send(request(
        "GET",
        &format!("/api/v0/searches/{id}/responses"),
        None,
      ))
      .await;
    assert_eq!(responses.status, 200);
    assert_eq!(responses.json(), json!([]), "none were ever stored");
    let cancel = request("PUT", &format!("/api/v0/searches/{id}"), None);
    assert_eq!(app.send(cancel).await.status, 304, "it ended already");
    let delete = || request("DELETE", &format!("/api/v0/searches/{id}"), None);
    assert_eq!(app.send(delete()).await.status, 204);
    assert_eq!(app.send(delete()).await.status, 404);
    let gone = request("PUT", &format!("/api/v0/searches/{id}"), None);
    assert_eq!(app.send(gone).await.status, 404);
  }

  #[tokio::test]
  async fn a_search_keeps_the_token_the_client_sends_it_under_from_its_start() {
    use std::future::{Future, poll_fn};
    use std::task::Poll;

    use crate::testing::soulseek::{self, Server};
    use soulseek_proto::ServerRequest;

    let app = soulseek::app(TRUSTED).await;
    let mut server = Server::silent().await;
    server.login(&app).await;
    let mut sent = async || {
      server
        .received(|request| match request {
          ServerRequest::FileSearch(search) => Some(search.token),
          _ => None,
        })
        .await
    };
    let start = |id: Uuid| {
      let body = json!({ "id": id, "searchText": "pink floyd", "searchTimeout": 60_000 });
      request("POST", "/api/v0/searches", Some(body))
    };
    let stored = async |id: Uuid| {
      app
        .send(request("GET", &format!("/api/v0/searches/{id}"), None))
        .await
        .json()["token"]
        .clone()
    };

    let answered = Uuid::new_v4();
    let started = app.send(start(answered)).await;
    assert_eq!(started.status, 200);
    let token = sent().await;
    assert_eq!(started.json()["token"], token);
    assert_eq!(stored(answered).await, token);

    // a request dropped once the search is handed to the client, before the client took it
    let dropped = Uuid::new_v4();
    let mut post = Box::pin(app.send(start(dropped)));
    let handed = tokio::time::timeout(Duration::from_secs(10), async {
      loop {
        let ended = poll_fn(|cx| Poll::Ready(post.as_mut().poll(cx).is_ready())).await;
        assert!(!ended, "the request ended before it could be dropped");
        if app.state.searches.running().contains_key(&dropped) {
          return;
        }
        tokio::task::yield_now().await;
      }
    })
    .await;
    assert!(handed.is_ok(), "the search was never handed to the client");
    drop(post);
    let token = sent().await;
    assert_eq!(stored(dropped).await, token);
  }

  #[tokio::test]
  async fn a_search_past_the_bound_waits_queued_until_a_slot_frees_or_the_session_ends() {
    use crate::testing::soulseek::{self, Server};
    use soulseek_proto::ServerRequest;

    let config = format!("{TRUSTED}[soulseek.search]\nmax_concurrent = 1\n");
    let app = soulseek::app(&config).await;
    let mut server = Server::silent().await;
    server.login(&app).await;
    let start = async |text: &str| {
      let id = Uuid::new_v4();
      let body = json!({ "id": id, "searchText": text, "searchTimeout": 60_000 });
      let started = app
        .send(request("POST", "/api/v0/searches", Some(body)))
        .await;
      assert_eq!(started.status, 200, "{:?}", started.body);
      (id, started.json()["state"].clone())
    };
    let state = async |id: Uuid| {
      app
        .send(request("GET", &format!("/api/v0/searches/{id}"), None))
        .await
        .json()["state"]
        .clone()
    };
    let sent = |request: &ServerRequest| match request {
      ServerRequest::FileSearch(search) => Some(search.query.clone()),
      _ => None,
    };
    let any_sent = |request: &ServerRequest| matches!(request, ServerRequest::FileSearch(_));

    let (first, _) = start("first one").await;
    assert_eq!(server.received(sent).await, "first one");
    let (second, told) = start("second one").await;
    assert_eq!(told, "Queued");
    assert!(
      !server.receives(Duration::from_millis(500), any_sent).await,
      "the second waits for the first"
    );
    assert_eq!(state(second).await, "Queued");
    let cancel = request("PUT", &format!("/api/v0/searches/{first}"), None);
    assert_eq!(app.send(cancel).await.status, 200);
    assert_eq!(server.received(sent).await, "second one");

    // one waiting when the session ends ends with it, though its slot is not freed by the end
    let cancel = request("PUT", &format!("/api/v0/searches/{second}"), None);
    assert_eq!(app.send(cancel).await.status, 200);
    let _held = app.state.searches.slots.clone().acquire_owned().await;
    let (third, _) = start("third one").await;
    server.drop_session(&app).await;
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
      while state(third).await != "Completed, Errored" {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
    })
    .await;
    assert!(ended.is_ok(), "{}", state(third).await);
  }

  #[tokio::test]
  async fn a_search_waiting_for_a_slot_is_cancelled_at_once_and_never_sent() {
    use crate::testing::soulseek::{self, Server};
    use soulseek_proto::ServerRequest;

    let config = format!("{TRUSTED}[soulseek.search]\nmax_concurrent = 1\n");
    let app = soulseek::app(&config).await;
    let mut server = Server::silent().await;
    server.login(&app).await;
    let start = async |text: &str| {
      let id = Uuid::new_v4();
      let body = json!({ "id": id, "searchText": text, "searchTimeout": 60_000 });
      let started = app
        .send(request("POST", "/api/v0/searches", Some(body)))
        .await;
      assert_eq!(started.status, 200, "{:?}", started.body);
      id
    };
    let sent = |request: &ServerRequest| match request {
      ServerRequest::FileSearch(search) => Some(search.query.clone()),
      _ => None,
    };
    start("first one").await;
    assert_eq!(server.received(sent).await, "first one");
    let waiting = start("second one").await;
    let before = tokio::time::Instant::now();
    let cancel = request("PUT", &format!("/api/v0/searches/{waiting}"), None);
    assert_eq!(app.send(cancel).await.status, 200);
    assert!(
      before.elapsed() < ENDING,
      "the cancel waited the search out"
    );
    // the end is written once the search's task has seen the cancel
    let state = async || {
      app
        .send(request("GET", &format!("/api/v0/searches/{waiting}"), None))
        .await
        .json()["state"]
        .clone()
    };
    let ended = tokio::time::timeout(ENDING, async {
      while state().await != "Completed, Cancelled" {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
    })
    .await;
    assert!(ended.is_ok(), "{}", state().await);
    let any_sent = |request: &ServerRequest| matches!(request, ServerRequest::FileSearch(_));
    assert!(!server.sent_by_now(&app, any_sent).await);
  }

  #[tokio::test]
  async fn the_list_answers_with_the_other_searches_when_one_row_holds_an_unknown_state() {
    let app = app(TRUSTED, &[]).await;
    let known = "00000000-0000-4000-8000-0000000000aa";
    let odd = "00000000-0000-4000-8000-0000000000bb";
    for id in [known, odd] {
      let start = json!({ "id": id, "searchText": "pink floyd" });
      let refused = app
        .send(request("POST", "/api/v0/searches", Some(start)))
        .await;
      assert_eq!(
        refused.status, 409,
        "kept ended, since we are not logged in"
      );
    }
    // completed without a way it ended, which nothing writes
    app
      .state
      .searches
      .database()
      .write(move |conn| conn.execute("UPDATE searches SET state = 4 WHERE id = ?1", [odd]))
      .await
      .unwrap();
    let listed = app.send(request("GET", "/api/v0/searches", None)).await;
    assert_eq!(listed.status, 200, "{:?}", listed.body);
    let listed = listed.json();
    let ids: Vec<&str> = listed
      .as_array()
      .unwrap()
      .iter()
      .filter_map(|search| search["id"].as_str())
      .collect();
    assert!(ids.contains(&known), "{ids:?}");
  }

  #[test]
  fn the_apis_queue_bound_drops_a_queue_as_long_as_it() {
    let bound = queue_bound;
    assert_eq!(
      bound(Some(3)),
      2,
      "the client keeps a queue as long as its bound"
    );
    assert_eq!(bound(None), u32::MAX);
  }

  #[test]
  fn a_search_needs_a_term_that_is_not_excluded() {
    let message = |text: &str| format!("{:?}", searchable(text).unwrap_err());
    assert!(searchable("pink floyd -live").is_ok());
    assert!(searchable("a pink").is_ok(), "one long term is enough");
    assert!(searchable("\u{e9}t\u{e9}").is_ok(), "characters, not bytes");
    assert!(message("   ").contains("cannot be null"));
    assert!(message("-live --remix").contains("non-exclusion term\""));
    assert!(
      message("- a b -live").contains("length greater than 1"),
      "a lone dash is short"
    );
    assert!(message("\u{e9} x").contains("length greater than 1"));
  }

  #[test]
  fn a_term_of_one_character_is_left_out_of_the_text_sent() {
    assert_eq!(
      normalized("a animals -x"),
      "animals -x",
      "one character is too short"
    );
    assert_eq!(normalized("é pink"), "pink", "characters, not bytes");
  }

  #[tokio::test]
  async fn a_rooms_search_reaches_every_room_joined_and_a_buddies_search_the_buddies_online() {
    let app = app("", &[]).await;
    let searches = &app.state.searches;
    let reached = |scope_type, subjects: &[&str]| {
      searches.reached(&SearchScope {
        scope_type,
        subjects: subjects.iter().map(|s| s.to_string()).collect(),
      })
    };
    assert!(
      reached(SearchScopeType::Rooms, &[]).is_err(),
      "no room joined"
    );
    app
      .state
      .state
      .update(|state| state.rooms = vec!["indie".into(), "jazz".into()]);
    assert_eq!(
      reached(SearchScopeType::Rooms, &[]).unwrap().subjects,
      ["indie", "jazz"]
    );
    assert_eq!(
      reached(SearchScopeType::Rooms, &["jazz"]).unwrap().subjects,
      ["jazz"]
    );
    assert!(reached(SearchScopeType::Rooms, &["metal"]).is_err());

    let users = &app.state.users;
    assert!(reached(SearchScopeType::Buddies, &[]).is_err(), "no buddy");
    for name in ["alice", "bob"] {
      app
        .state
        .services
        .users
        .set_buddy(name, Default::default())
        .await
        .unwrap();
    }
    assert!(
      reached(SearchScopeType::Buddies, &[]).is_err(),
      "no buddy known online"
    );
    users.privileged_listed(&["alice".to_string(), "bob".to_string()]);
    users
      .status_received("alice", api_types::users::UserPresence::Away, false, false)
      .await;
    users
      .status_received("bob", api_types::users::UserPresence::Offline, false, false)
      .await;
    assert_eq!(
      reached(SearchScopeType::Buddies, &[]).unwrap().subjects,
      ["alice"]
    );
    assert!(
      reached(SearchScopeType::Buddies, &["alice"]).is_err(),
      "a buddies search names no one itself"
    );
  }
}
