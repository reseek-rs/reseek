//! Rooms: joining and leaving, at every login (the configured rooms, then every room someone
//! asked to join and nobody left, before a restart too) and when the configuration adds a room,
//! what is said and who is there, the tickers, the private rooms we belong to and the server's room
//! list. Each room's stored history is read in `stored`.

mod events;
pub mod history;
mod private;
mod stored;
pub mod tracker;

pub use events::room_of;

use soulseek_client::soulseek_proto;
use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use api_types::live::LiveFrame;
use api_types::messaging::NotifyLevel;
use api_types::messaging::rooms::{
  JoinRoom, JoinedRoom, Room, RoomInfo, RoomMessagesQuery, RoomTicker, RoomUser,
};
use api_types::users::blocking::BlockScope;
use chrono::Utc;
use reseek_core::error::ServiceError;
use reseek_core::turns::Turns;
use reseek_shares::db::DbError;
use reseek_shares::lock;
use soulseek_client::error::RoomKind;
use soulseek_client::{Client, Error as ClientError, ErrorKind};
use soulseek_proto::RoomType;
use soulseek_proto::server::{RoomData, RoomList};
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, debug, info, info_span, trace, warn};

use super::Messaging;
use super::conversations::unsent;
use crate::Joined;
use tracker::{Tracker, country_of};

/// How long the server's room list is served again before it is asked for anew.
pub(super) const LIST_FOR: Duration = Duration::from_secs(60);

/// How many of the answers to our own asks for the room list are told apart from a list the
/// server sends on its own, while their events wait to be followed.
const ASKED_KEPT: usize = 8;

/// How many of a room's latest messages a room is shown with.
const LATEST: u32 = 250;

/// How long a room the server refused after a login waits before each of the tries after the
/// first; one refused every time is left for the user to join.
const REJOIN_AGAIN: [Duration; 2] = [Duration::from_secs(10), Duration::from_secs(30)];

/// The rooms we are in and the server's room list as it last sent it.
#[derive(Default)]
pub struct Rooms {
  tracker: Mutex<Tracker>,
  available: tokio::sync::Mutex<Available>,
  /// one join of a room at a time, by room name
  pub(super) joins: Turns,
  /// held from reading the rooms we are in to pushing them, so the last push has the newest
  pushing: tokio::sync::Mutex<()>,
  /// the rooms waiting to be joined again after a loss of client events
  reading_again: Mutex<ReadingAgain>,
}

/// The rooms joined again after losses of client events, by one pass at a time.
#[derive(Default)]
struct ReadingAgain {
  /// the rooms still to be read, in turn
  waiting: VecDeque<String>,
  /// the room the pass reads next, until its leave is sent; a loss meanwhile is read by that
  /// join
  taken: Option<String>,
  /// the session row the newest loss began
  row: i64,
  /// the number of the pass under way, and its token, a child of its session's
  pass: Option<(u64, CancellationToken)>,
  /// how many passes were started
  passes: u64,
}

/// The server's room list served for the next while, and the answers to our own asks for it.
#[derive(Default)]
struct Available {
  /// on the runtime's clock, which a test can move
  list: Option<(tokio::time::Instant, Arc<RoomList>)>,
  /// the answers asked for whose event has not come yet, oldest first; the client raises each
  /// answer as an event too, which is not stored again, as it can come after a change that
  /// forgot the list
  asked: VecDeque<Weak<RoomList>>,
}

impl Rooms {
  pub(crate) fn tracker(&self) -> MutexGuard<'_, Tracker> {
    lock(&self.tracker)
  }
}

/// Why a join did not end with us in the room.
#[derive(Debug)]
enum NotJoined {
  /// the client's join failed
  Client(ClientError),
  /// the session is not logged in, as said
  LoggedOut(String),
  /// the room was left while it was being joined
  Left,
}

impl From<ClientError> for NotJoined {
  fn from(error: ClientError) -> Self {
    Self::Client(error)
  }
}

impl std::fmt::Display for NotJoined {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Client(error) => error.fmt(f),
      Self::LoggedOut(message) => f.write_str(message),
      Self::Left => f.write_str("the room was left while it was being joined"),
    }
  }
}

/// The name the session is logged in as, which `verb` needs.
fn own_username(client: &Client, verb: &str) -> Result<String, NotJoined> {
  client.username().ok_or_else(|| {
    NotJoined::LoggedOut(format!(
      "the server connection must be connected and logged in to {verb} (currently: {})",
      client.state()
    ))
  })
}

fn internal(error: DbError) -> ServiceError {
  ServiceError::internal(error)
}

fn not_in(room: &str) -> ServiceError {
  ServiceError::not_found(format!("The room {room} is not joined"))
}

/// The answer to a join the server refused.
fn refused(error: NotJoined) -> ServiceError {
  let error = match error {
    NotJoined::Client(error) => error,
    NotJoined::LoggedOut(detail) => return ServiceError::conflict("Not logged in", Some(detail)),
    NotJoined::Left => {
      return ServiceError::upstream("Could not reach the server", Some(error.to_string()));
    }
  };
  match error.kind() {
    ErrorKind::Room(RoomKind::JoinForbidden) => {
      ServiceError::forbidden("A private room with this name already exists")
    }
    ErrorKind::InvalidArgument => ServiceError::bad_request(error.to_string()),
    _ => unsent(error),
  }
}

impl Messaging {
  /// Whether the room `name` is tracked.
  fn tracks(&self, name: &str) -> Result<(), ServiceError> {
    match self.rooms.tracker().get(name) {
      Some(_) => Ok(()),
      None => Err(not_in(name)),
    }
  }

  /// Whether we can say something in the room `name`: the server has us in it, or we are not
  /// logged in, which the client then says.
  fn speaks_in(&self, name: &str) -> Result<(), ServiceError> {
    let joined = match self.rooms.tracker().get(name) {
      Some(room) => room.joined,
      None => return Err(not_in(name)),
    };
    if !joined && self.logged_in_now() {
      return Err(ServiceError::conflict(
        format!("The room {name} has not been joined again since the connection was lost"),
        None,
      ));
    }
    Ok(())
  }

  /// `State.rooms` as the tracker has them; the tracker is held until the state has them, so
  /// the last of two changes made at once is the one kept.
  fn rooms_changed(&self) {
    let tracker = self.rooms.tracker();
    let joined = tracker.joined_names();
    self.state.update(|state| state.rooms = joined);
  }

  /// The connection was lost: no room has us until we join again.
  pub(super) fn rooms_disconnected(&self) {
    self.rooms.tracker().disconnected();
    self.rooms_changed();
  }

  /// Joins `name`, unless the server has us in it already in this session, which is `None`. It
  /// is asked for as a private room when `private` or when the server last let us into it as
  /// one, so a private room gone meanwhile is made again as ours, never as a public room. A
  /// server that has us in the room although we do not know it, which it says by not answering,
  /// is made to forget it by leaving, and the room is joined again once. A join someone `asked`
  /// for through the UI or the API is remembered, so the room is joined again after a start
  /// until it is left. `leaves` is the room's leave count when the join was decided on: a leave
  /// since then, before the join or while it is under way, wins. Joins of one room go one at a
  /// time.
  async fn join_now(
    &self,
    name: &str,
    private: bool,
    asked: bool,
    leaves: u64,
  ) -> Result<Option<Room>, NotJoined> {
    self
      .join_room(name, private, asked, leaves)
      .instrument(info_span!("room", room = name))
      .await
  }

  async fn join_room(
    &self,
    name: &str,
    private: bool,
    asked: bool,
    leaves: u64,
  ) -> Result<Option<Room>, NotJoined> {
    let _turn = self.rooms.joins.take(name).await;
    self.join_in_turn(name, private, asked, leaves).await
  }

  /// [`Messaging::join_room`] for a caller holding the room's turn.
  async fn join_in_turn(
    &self,
    name: &str,
    private: bool,
    asked: bool,
    leaves: u64,
  ) -> Result<Option<Room>, NotJoined> {
    if self
      .rooms
      .tracker()
      .get(name)
      .is_some_and(|room| room.joined)
    {
      return Ok(None);
    }
    if self.rooms.tracker().leaves(name) != leaves {
      return Err(NotJoined::Left);
    }
    let client = self.client();
    // the session's name marks us among the members; taken before the join is sent
    let us = own_username(client, &format!("join chat room {name}"))?;
    let private = private || self.joined_private(name).await;
    let data = match self.ask_to_join(name, private).await {
      Ok(data) => data,
      Err(e) => {
        self.rooms.tracker().not_joined(name);
        return Err(e.into());
      }
    };
    let room = {
      let mut tracker = self.rooms.tracker();
      // a leave while the join was under way wins: the room stays left
      if tracker.leaves(name) == leaves {
        tracker.joined(&data, &us);
        Some(tracker.room(name).expect("the room was just tracked"))
      } else {
        tracker.not_joined(name);
        None
      }
    }
    .map(|room| self.marked(room));
    let Some(room) = room else {
      debug!(
        room = name,
        "the room was left while it was being joined; left again"
      );
      if let Err(e) = client.rooms().leave(name).await {
        debug!(room = name, error = %e, "room joined after it was left not left again");
      }
      return Err(NotJoined::Left);
    };
    self.rooms_changed();
    // the server's list taken before we created a private room does not list it as ours
    if data
      .private
      .as_ref()
      .is_some_and(|private| private.owner == us)
    {
      self.forget_room_list().await;
    }
    let countries = data
      .users
      .iter()
      .filter_map(|user| Some((user.username.clone(), country_of(user)?.to_string())))
      .collect();
    self.users.countries_seen(countries).await;
    let room_name = name.to_string();
    let now = Utc::now();
    let private = data.private.is_some();
    if let Err(e) = self
      .db
      .write(move |conn| history::joined(conn, &room_name, now, asked, private))
      .await
    {
      warn!(room = name, error = %e, "room join not noted");
    }
    // the room as it is now, with what came in it since the join
    self.push_room(name);
    self.push_rooms().await;
    Ok(Some(room))
  }

  /// Whether the server last let us into `name` as a private room; a read that fails is taken
  /// for no.
  async fn joined_private(&self, name: &str) -> bool {
    let room = name.to_string();
    match self
      .db
      .read(move |conn| history::private(conn, &room))
      .await
    {
      Ok(private) => private,
      Err(e) => {
        warn!(room = name, error = %e, "whether the room is private not read; joined as asked");
        false
      }
    }
  }

  /// Sends the join of `name` and waits for its answer. What the server says in the room from
  /// the moment the join is sent is held for it.
  async fn ask_to_join(&self, name: &str, private: bool) -> Result<Arc<RoomData>, ClientError> {
    let room_type = if private {
      RoomType::Private
    } else {
      RoomType::Public
    };
    let client = self.client();
    self.rooms.tracker().joining(name);
    match client.rooms().join(name, room_type).await {
      Err(e) if e.kind() == ErrorKind::NoResponse => {
        debug!(
          room = name,
          "the server has us in the room already; left and joined again"
        );
        if let Err(e) = client.rooms().leave(name).await {
          debug!(room = name, error = %e, "room not left before joining it again");
        }
        // what the server said while it had us in the room belongs to no join of ours
        self.rooms.tracker().joining(name);
        client.rooms().join(name, room_type).await
      }
      joined => joined,
    }
  }

  /// The server put us in `name` after the join that asked for it gave up, which was told it
  /// failed: once no join of the room is under way, the room is left unless one joined it
  /// meanwhile, so the server has us only in the rooms we show.
  pub(crate) fn entered_late(&self, name: String) {
    let this = self.this();
    self.tasks.spawn(
      async move {
        let _turn = this.rooms.joins.take(&name).await;
        if this
          .rooms
          .tracker()
          .get(&name)
          .is_some_and(|room| room.joined)
        {
          return debug!(room = name, "room entered late, and joined since");
        }
        match this.client().rooms().leave(&name).await {
          Ok(()) => debug!(room = name, "room entered after its join gave up; left"),
          Err(e) => debug!(room = name, error = %e, "room entered after its join gave up not left"),
        }
      }
      .in_current_span(),
    );
  }

  /// Forgets the server's room list after a change to our rooms it predates, so the next look
  /// at it asks the server.
  pub(super) async fn forget_room_list(&self) {
    self.rooms.available.lock().await.list = None;
  }

  /// Keeps a room list the server sent on its own as the list served for the next while. The
  /// server sends one after a login and after a change to our private rooms, and that one lists
  /// the change already. The answer to our own ask, kept when it came, is not kept again.
  pub async fn room_list_received(&self, list: Arc<RoomList>) {
    let mut available = self.rooms.available.lock().await;
    let asked = available
      .asked
      .iter()
      .position(|answer| std::ptr::eq(answer.as_ptr(), Arc::as_ptr(&list)));
    if let Some(at) = asked {
      // answers come in the order they were asked, so the ones before it lost their event
      available.asked.drain(..=at);
      return trace!("room list asked for received");
    }
    debug!(
      public = list.public.len(),
      owned = list.owned.len(),
      member = list.private.len(),
      "room list received"
    );
    available.list = Some((tokio::time::Instant::now(), list));
  }

  /// Pushes the rooms we are in. One push at a time, each reading the rooms after the one
  /// before it was sent, so a push read before a change is never sent after it.
  async fn push_rooms(&self) {
    let _pushing = self.rooms.pushing.lock().await;
    match self.joined_rooms().await {
      Ok(rooms) => self.live.publish(LiveFrame::RoomsList(rooms)),
      Err(e) => warn!(error = ?e, "rooms not read to push them"),
    }
    self.unread.changed();
  }

  /// After a login: the configured rooms are joined, then the rooms we were in before the
  /// connection was lost, then the rooms someone asked to join before the last stop and nobody
  /// left, and the gap since the last session is pushed. None of these joins is remembered
  /// anew. A room the server refuses stays among the rooms, not joined, and is tried twice more
  /// a little later; one refused every time is marked refused, its history kept, until someone
  /// joins or leaves it. The tries stop with the session.
  pub(super) fn rejoin(&self) {
    let configured = self.config.current().values.rooms.clone();
    let tracked: Vec<String> = self
      .rooms
      .tracker()
      .rooms()
      .iter()
      .map(|room| room.name.clone())
      .collect();
    // a room left from here on is not joined by this login
    let leaves = self.rooms.tracker().leave_counts();
    let session = lock(&self.session_ends).clone();
    let this = self.this();
    self.tasks.spawn(
      async move {
        let remembered = match this.db.read(history::remembered).await {
          Ok(remembered) => remembered,
          Err(e) => {
            warn!(error = %e, "the rooms joined before the last stop not read; not joined again");
            Vec::new()
          }
        };
        let mut rooms: Vec<(String, u64)> = Vec::new();
        for room in configured.into_iter().chain(tracked).chain(remembered) {
          if !rooms.iter().any(|(listed, _)| *listed == room) {
            let left = leaves.get(&room).copied().unwrap_or(0);
            rooms.push((room, left));
          }
        }
        let refused = this.rejoin_rooms(rooms, &session).await;
        this.push_gap().await;
        let again = |rooms| this.rejoin_rooms(rooms, &session);
        this.try_again(refused, &session, again).await;
      }
      .in_current_span(),
    );
  }

  /// The tries after a login's first for the rooms it left `refused`: after each of the waits,
  /// the rooms still among ours and not joined are tried with `again`. Those refused at every try are
  /// marked refused, left for the user to join. Stops when `session` ends, as the next login
  /// tries them.
  async fn try_again<F>(
    &self,
    mut refused: Vec<(String, NotJoined)>,
    session: &CancellationToken,
    mut again: impl FnMut(Vec<(String, u64)>) -> F,
  ) where
    F: Future<Output = Vec<(String, NotJoined)>>,
  {
    for wait in REJOIN_AGAIN {
      if refused.is_empty() {
        return;
      }
      debug!(
        rooms = refused.len(),
        after = %humantime::format_duration(wait),
        "rooms not joined after the login; trying again after a wait"
      );
      tokio::select! {
        () = session.cancelled() => {
          return debug!("session ended; the rooms refused are joined at the next login");
        }
        () = tokio::time::sleep(wait) => {}
      }
      // a room left or joined meanwhile is not tried again
      let rooms = {
        let tracker = self.rooms.tracker();
        refused
          .into_iter()
          .filter(|(room, _)| tracker.get(room).is_some_and(|tracked| !tracked.joined))
          .map(|(room, _)| {
            let leaves = tracker.leaves(&room);
            (room, leaves)
          })
          .collect()
      };
      refused = again(rooms).await;
    }
    let mut marked = false;
    for (room, error) in refused {
      if self.rooms.tracker().mark_refused(&room) {
        warn!(
          room,
          tries = REJOIN_AGAIN.len() + 1,
          %error,
          "room not joined at any try after the login; left for the user to join"
        );
        marked = true;
      }
    }
    if marked {
      self.push_rooms().await;
    }
  }

  /// Whether `session` is over, so a join that failed was cut short by its end rather than
  /// refused: it ended, or the client is no longer logged in.
  fn session_over(&self, session: &CancellationToken) -> bool {
    session.is_cancelled() || !self.logged_in_now()
  }

  /// Joins `rooms` in turn after a login, each with its leave count when the list was made, and
  /// returns those not joined, each with why and kept among the rooms, not joined. A room left
  /// since its count was read is skipped. Stops once `session` ended, as the next login joins
  /// them.
  async fn rejoin_rooms(
    &self,
    rooms: Vec<(String, u64)>,
    session: &CancellationToken,
  ) -> Vec<(String, NotJoined)> {
    let mut refused = Vec::new();
    let mut kept = false;
    for (room, leaves) in rooms {
      match self.join_now(&room, false, false, leaves).await {
        Ok(Some(_)) => info!(room, "room joined"),
        Ok(None) => debug!(room, "room joined already"),
        Err(NotJoined::Left) => debug!(room, "room left while it was being joined"),
        Err(e) if self.session_over(session) => {
          debug!(room, error = %e, "room not joined; the session ended");
          break;
        }
        Err(e) => {
          debug!(room, error = %e, "room not joined after the login");
          kept |= self.rooms.tracker().keep(&room, leaves);
          refused.push((room, e));
        }
      }
    }
    if kept {
      self.push_rooms().await;
    }
    refused
  }

  /// Client events were lost within the session `row` began, so who came and went in the rooms,
  /// their presence and the tickers may be out of date, and only a join makes the server send
  /// them again: each room the server has us in is left and joined again, one after another.
  /// Once they all are, the session is taken to begin then, as we were out of the rooms until
  /// then, and its gap is pushed again. A loss while they are joined adds the rooms not waiting
  /// already to the same pass, so a room is left and joined once more at most for any number
  /// of losses during the pass. The end of the session stops the pass between two rooms.
  pub(super) fn read_rooms_again(&self, row: i64) {
    let rooms = self.rooms.tracker().joined_names();
    let session = lock(&self.session_ends).clone();
    let (pass, reading) = {
      let mut again = lock(&self.rooms.reading_again);
      if again
        .pass
        .as_ref()
        .is_some_and(|(_, reading)| reading.is_cancelled())
      {
        // the pass of a session that ended, not stopped yet
        again.waiting.clear();
        again.taken = None;
        again.pass = None;
      }
      for room in rooms {
        if !again.waiting.contains(&room) && again.taken.as_ref() != Some(&room) {
          again.waiting.push_back(room);
        }
      }
      again.row = row;
      if again.pass.is_some() {
        return debug!("rooms read again by the pass under way");
      }
      again.passes += 1;
      let reading = session.child_token();
      again.pass = Some((again.passes, reading.clone()));
      (again.passes, reading)
    };
    let this = self.this();
    self.tasks.spawn(
      async move {
        let row = loop {
          let room = {
            let mut again = lock(&this.rooms.reading_again);
            if reading.is_cancelled() {
              if again.pass.as_ref().is_some_and(|(at, _)| *at == pass) {
                again.waiting.clear();
                again.taken = None;
                again.pass = None;
              }
              return debug!("rooms no longer read again; the session ended");
            }
            again.taken = again.waiting.pop_front();
            let Some(room) = again.taken.clone() else {
              again.pass = None;
              break again.row;
            };
            room
          };
          this
            .join_again(&room, &session)
            .instrument(info_span!("room", room))
            .await;
        };
        this.rooms_read_again(row).await;
      }
      .in_current_span(),
    );
  }

  /// Leaves `name` and joins it again, unless it is not joined or is left meanwhile. A join the
  /// server refuses leaves the room not joined, marked refused for the user to join; one cut
  /// short by the end of `session` is left to the next login.
  async fn join_again(&self, name: &str, session: &CancellationToken) {
    let _turn = self.rooms.joins.take(name).await;
    // what is lost in the room from here on is read by this join
    lock(&self.rooms.reading_again).taken = None;
    let leaves = {
      let tracker = self.rooms.tracker();
      if !tracker.get(name).is_some_and(|room| room.joined) {
        return;
      }
      tracker.leaves(name)
    };
    match self.client().rooms().leave(name).await {
      // the server answers nothing for a room it does not have us in, so we are out either way
      Ok(()) => {}
      Err(e) if e.kind() == ErrorKind::NoResponse => {}
      Err(e) => return debug!(room = name, error = %e, "room not left to join it again"),
    }
    // a leave meanwhile took the room off the tracker, and only a join, which waits for the turn
    // held here, tracks it again
    if !self.rooms.tracker().out_of(name) {
      return debug!(room = name, "room left while it was joined again");
    }
    match self.join_in_turn(name, false, false, leaves).await {
      Ok(_) => debug!(
        room = name,
        "room joined again after client events were lost"
      ),
      Err(NotJoined::Left) => debug!(room = name, "room left while it was being joined"),
      Err(e) if self.session_over(session) => {
        debug!(room = name, error = %e, "room not joined again; the session ended");
      }
      Err(e) => {
        warn!(
          room = name,
          error = %e,
          "room not joined again after client events were lost; left for the user to join"
        );
        self.rooms.tracker().mark_refused(name);
        self.rooms_changed();
        self.push_rooms().await;
      }
    }
  }

  /// The configured rooms changed from `previous` to `current`: the rooms added are joined
  /// now while logged in; the rooms taken off are not left.
  pub fn configured_rooms_changed(&self, previous: &[String], current: &[String]) {
    let added: Vec<String> = current
      .iter()
      .filter(|room| !previous.contains(room))
      .cloned()
      .collect();
    if added.is_empty() {
      return;
    }
    info!(
      rooms = added.join(", "),
      "rooms added to the configuration; joining them"
    );
    if !self.logged_in_now() {
      return debug!("not logged in; the rooms added are joined at the next login");
    }
    let added: Vec<(String, u64)> = {
      let tracker = self.rooms.tracker();
      added
        .into_iter()
        .map(|room| {
          let leaves = tracker.leaves(&room);
          (room, leaves)
        })
        .collect()
    };
    let this = self.this();
    self.tasks.spawn(
      async move {
        for (room, leaves) in added {
          match this.join_now(&room, false, false, leaves).await {
            Ok(Some(_)) => info!(room, "room joined"),
            Ok(None) => debug!(room, "room joined already"),
            Err(NotJoined::Left) => debug!(room, "room left while it was being joined"),
            Err(e) => warn!(room, error = %e, "room not joined"),
          }
        }
      }
      .in_current_span(),
    );
  }

  /// Joins the room `request` names for the API. The join runs to its end, so a request
  /// dropped while the server is asked leaves no join half done.
  pub(super) async fn join(&self, request: JoinRoom) -> Result<Joined, ServiceError> {
    let leaves = self.rooms.tracker().leaves(&request.name);
    let room = self
      .to_the_end(move |this| async move {
        this
          .join_now(&request.name, request.private, true, leaves)
          .await
      })
      .await?
      .map_err(refused)?;
    Ok(room.map_or(Joined::Already, Joined::New))
  }

  /// Leaves `room`. The leave runs to its end, so a request dropped once the server is told
  /// leaves no room the server took us out of still listed.
  pub(super) async fn leave(&self, room: &str) -> Result<(), ServiceError> {
    let room = room.to_string();
    self
      .to_the_end(move |this| async move {
        let span = info_span!("room", room);
        this.leave_room(&room).instrument(span).await
      })
      .await?
  }

  async fn leave_room(&self, room: &str) -> Result<(), ServiceError> {
    let joined = match self.rooms.tracker().get(room) {
      Some(tracked) => tracked.joined,
      None => return Err(not_in(room)),
    };
    // a room the lost connection took us out of is only forgotten
    if joined {
      match self.client().rooms().leave(room).await {
        Ok(()) => {}
        // the server answers a leave of a room it does not have us in with nothing, so we are
        // out of the room either way
        Err(detail) if detail.kind() == ErrorKind::NoResponse => {
          debug!(room, %detail, "the leave went unanswered; the room is taken for left");
        }
        Err(e) => return Err(unsent(e)),
      }
    }
    self.forgotten(room).await;
    Ok(())
  }

  /// Takes `room` off the rooms we are in and the ones joined again after a start.
  async fn forgotten(&self, room: &str) {
    self.rooms.tracker().left(room);
    self.rooms_changed();
    self.note_left(room).await;
    self.push_rooms().await;
  }

  /// Notes that we left `room`, so it is not joined again after a start.
  async fn note_left(&self, room: &str) {
    let room_name = room.to_string();
    let now = Utc::now();
    if let Err(e) = self
      .db
      .write(move |conn| history::left(conn, &room_name, now))
      .await
    {
      warn!(room, error = %e, "room leave not noted");
    }
  }

  pub(super) async fn send_room(&self, room: &str, message: String) -> Result<(), ServiceError> {
    self.speaks_in(room)?;
    self
      .client()
      .rooms()
      .say(room, &message)
      .await
      .map_err(unsent)
  }

  pub(super) async fn set_ticker(&self, room: &str, ticker: String) -> Result<(), ServiceError> {
    self.speaks_in(room)?;
    self
      .client()
      .rooms()
      .set_ticker(room, &ticker)
      .await
      .map_err(unsent)
  }

  /// Of the users with `tickers`, those whose room messages are hidden.
  pub(super) fn hidden_of<'a>(
    &self,
    tickers: impl IntoIterator<Item = &'a String>,
  ) -> BTreeSet<String> {
    tickers
      .into_iter()
      .filter(|username| self.users.is_blocked(username, None, BlockScope::Rooms))
      .cloned()
      .collect()
  }

  /// `room` with the tickers of users whose room messages are hidden marked hidden and its users'
  /// countries filled in, as it is handed out; the room keeps who was marked, so a block that
  /// changes nothing pushes nothing.
  pub(super) fn marked(&self, room: Room) -> Room {
    self.marked_in(&mut self.rooms.tracker(), room)
  }

  /// [`Messaging::marked`] with the tracker held already.
  pub(super) fn marked_in(&self, tracker: &mut Tracker, mut room: Room) -> Room {
    let hidden = self.hidden_of(room.tickers.iter().map(|ticker| &ticker.username));
    for ticker in &mut room.tickers {
      ticker.hidden = hidden.contains(&ticker.username);
    }
    tracker.handed_out_hidden(&room.name, hidden);
    self.fill_countries(&mut room.users);
    room
  }

  /// Gives each of `users` the server named no country for the one the users directory has.
  pub(super) fn fill_countries(&self, users: &mut [RoomUser]) {
    for user in users.iter_mut().filter(|user| user.country_code.is_none()) {
      user.country_code = self.users.country_of(&user.username);
    }
  }

  pub(super) fn tickers(&self, room: &str) -> Result<Vec<RoomTicker>, ServiceError> {
    let tracked = self.rooms.tracker().room(room);
    tracked
      .map(|room| self.marked(room).tickers)
      .ok_or_else(|| not_in(room))
  }

  pub(super) async fn room(&self, name: &str) -> Result<Room, ServiceError> {
    let tracked = self.rooms.tracker().room(name);
    let mut room = tracked
      .map(|room| self.marked(room))
      .ok_or_else(|| not_in(name))?;
    let query = RoomMessagesQuery {
      before_local_id: None,
      after_local_id: None,
      limit: LATEST,
      include_hidden: false,
    };
    let room_name = name.to_string();
    let (messages, _) = self
      .db
      .read(move |conn| history::page(conn, &room_name, &query))
      .await
      .map_err(internal)?;
    room.messages = Some(messages);
    Ok(room)
  }

  pub(super) fn room_users(&self, room: &str) -> Result<Vec<RoomUser>, ServiceError> {
    let tracked = self.rooms.tracker().room(room);
    let mut users = tracked.ok_or_else(|| not_in(room))?.users;
    self.fill_countries(&mut users);
    Ok(users)
  }

  pub(super) async fn joined_rooms(&self) -> Result<Vec<JoinedRoom>, ServiceError> {
    let rooms: Vec<(String, u32, bool)> = self
      .rooms
      .tracker()
      .rooms()
      .iter()
      .map(|room| {
        (
          room.name.clone(),
          u32::try_from(room.users.len()).unwrap_or(u32::MAX),
          room.refused,
        )
      })
      .collect();
    self
      .db
      .read(move |conn| {
        rooms
          .into_iter()
          .map(|(name, user_count, refused)| {
            let unread = history::unread(conn, &name)?;
            Ok(JoinedRoom {
              notify: history::notify(conn, &name)?,
              last_message_at: history::newest(conn, &name)?,
              last_message: history::latest_shown(conn, &name)?,
              last_read_id: history::read_marker(conn, &name)?,
              unread: unread.unread,
              mentions: unread.mentions,
              user_count,
              refused,
              name,
            })
          })
          .collect()
      })
      .await
      .map_err(internal)
  }

  pub(super) async fn available_rooms(&self) -> Result<Vec<RoomInfo>, ServiceError> {
    let list = {
      let mut available = self.rooms.available.lock().await;
      match available
        .list
        .as_ref()
        .filter(|(at, _)| at.elapsed() < LIST_FOR)
      {
        Some((_, list)) => list.clone(),
        None => {
          let list = self.client().rooms().list().await.map_err(unsent)?;
          available.list = Some((tokio::time::Instant::now(), list.clone()));
          if available.asked.len() == ASKED_KEPT {
            available.asked.pop_front();
          }
          available.asked.push_back(Arc::downgrade(&list));
          list
        }
      }
    };
    let tracker = self.rooms.tracker();
    let info = |room: &soulseek_proto::server::RoomInfo, private: bool, owned: bool| RoomInfo {
      name: room.name.clone(),
      user_count: room.user_count,
      is_private: private,
      is_owned: owned,
      is_moderated: list.moderated_room_names.contains(&room.name),
      joined: tracker.get(&room.name).is_some_and(|r| r.joined),
    };
    let mut rooms: Vec<RoomInfo> = list.public.iter().map(|r| info(r, false, false)).collect();
    rooms.extend(list.private.iter().map(|r| info(r, true, false)));
    rooms.extend(list.owned.iter().map(|r| info(r, true, true)));
    Ok(rooms)
  }

  pub(super) async fn mark_read(&self, room: &str, local_id: i64) -> Result<(), ServiceError> {
    self.tracks(room)?;
    let name = room.to_string();
    self
      .db
      .write(move |conn| history::mark_read(conn, &name, local_id))
      .await
      .map_err(internal)?;
    self.unread.changed();
    Ok(())
  }

  pub(super) async fn set_room_notify(
    &self,
    room: &str,
    notify: NotifyLevel,
  ) -> Result<(), ServiceError> {
    self.tracks(room)?;
    let name = room.to_string();
    self
      .db
      .write(move |conn| history::set_notify(conn, &name, notify))
      .await
      .map_err(internal)?;
    self.push_rooms().await;
    Ok(())
  }
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;
  use std::time::Duration;

  use api_types::messaging::rooms::RoomMessagesQuery;
  use soulseek_client::soulseek_proto::server::{RoomInfo as Listed, RoomList};
  use tokio::time::Instant;
  use tokio_util::sync::CancellationToken;

  use super::{NotJoined, REJOIN_AGAIN};
  use crate::harness::{Harness, messaging};

  /// What the joined rooms say of `room`: whether it is listed and whether it is refused.
  async fn standing(harness: &Harness, room: &str) -> Option<bool> {
    let rooms = harness.messaging.joined_rooms().await.unwrap();
    let listed = rooms.iter().find(|listed| listed.name == room)?;
    Some(listed.refused)
  }

  /// Whether `room`'s history can be read.
  async fn readable(harness: &Harness, room: &str) -> bool {
    let query = RoomMessagesQuery {
      before_local_id: None,
      after_local_id: None,
      limit: 100,
      include_hidden: false,
    };
    harness.messaging.room_messages(room, query).await.is_ok()
  }

  /// What the tries after a login's first do with `lobby`, refused at the first, when every try
  /// refuses it and the session ends after `ends`, if ever: when each try came, by the clock.
  async fn tried_again(ends: Option<Duration>) -> (Harness, Vec<Duration>) {
    let harness = messaging("").await;
    let messaging = harness.messaging.clone();
    let leaves = messaging.rooms.tracker().leaves("lobby");
    messaging.rooms.tracker().keep("lobby", leaves);
    let session = CancellationToken::new();
    if let Some(ends) = ends {
      let ending = session.clone();
      tokio::spawn(async move {
        tokio::time::sleep(ends).await;
        ending.cancel();
      });
    }
    let started = Instant::now();
    let mut tries = Vec::new();
    let refused = |rooms: Vec<String>| -> Vec<(String, NotJoined)> {
      let refusal = |room| (room, NotJoined::LoggedOut("refused".into()));
      rooms.into_iter().map(refusal).collect()
    };
    let again = |rooms: Vec<(String, u64)>| {
      tries.push(started.elapsed());
      std::future::ready(refused(rooms.into_iter().map(|(room, _)| room).collect()))
    };
    let first = refused(vec!["lobby".to_string()]);
    messaging.try_again(first, &session, again).await;
    (harness, tries)
  }

  // the clock stands still while anything runs, so the waits are the shipped ones
  #[tokio::test(start_paused = true)]
  async fn a_room_refused_after_a_login_is_tried_twice_more_then_left_to_join() {
    let (harness, tries) = tried_again(None).await;
    let ten = REJOIN_AGAIN[0];
    assert_eq!(tries, [ten, ten + REJOIN_AGAIN[1]]);
    assert_eq!(
      standing(&harness, "lobby").await,
      Some(true),
      "shown refused"
    );
    assert!(
      readable(&harness, "lobby").await,
      "its history stays readable"
    );
  }

  #[tokio::test(start_paused = true)]
  async fn the_tries_after_a_login_stop_when_its_session_ends() {
    let ends = REJOIN_AGAIN[0] + Duration::from_secs(5);
    let (harness, tries) = tried_again(Some(ends)).await;
    assert_eq!(tries, [REJOIN_AGAIN[0]], "no try after the session ended");
    assert_eq!(
      standing(&harness, "lobby").await,
      Some(false),
      "not marked refused"
    );
  }

  #[tokio::test]
  async fn a_room_list_the_server_sends_on_its_own_is_served_without_asking() {
    // the engine is not connected, so a list it had to ask for would be refused
    let harness = messaging("").await;
    let messaging = &harness.messaging;
    let listed = |name: &str| Listed {
      name: name.into(),
      user_count: 1,
    };
    let list = RoomList {
      public: vec![listed("indie")],
      owned: vec![listed("ours")],
      private: Vec::new(),
      moderated_room_names: Vec::new(),
    };
    messaging.room_list_received(list.into()).await;
    let rooms = messaging.available_rooms().await.unwrap();
    let shown: Vec<(&str, bool)> = rooms
      .iter()
      .map(|room| (room.name.as_str(), room.is_owned))
      .collect();
    assert_eq!(shown, [("indie", false), ("ours", true)]);
  }

  #[tokio::test]
  async fn the_event_of_a_list_we_asked_for_does_not_bring_back_a_forgotten_list() {
    let harness = messaging("").await;
    let messaging = &harness.messaging;
    let answer = Arc::new(RoomList {
      public: Vec::new(),
      owned: Vec::new(),
      private: Vec::new(),
      moderated_room_names: Vec::new(),
    });
    // as an ask leaves it: the answer served, its event still to come
    {
      let mut available = messaging.rooms.available.lock().await;
      available.list = Some((tokio::time::Instant::now(), answer.clone()));
      available.asked.push_back(Arc::downgrade(&answer));
    }
    messaging.forget_room_list().await;
    messaging.room_list_received(answer).await;
    let available = messaging.rooms.available.lock().await;
    assert!(available.list.is_none(), "the list from before the change");
    assert!(available.asked.is_empty());
  }
}
