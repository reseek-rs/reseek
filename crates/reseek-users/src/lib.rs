//! The directory of users we dealt with: the row kept for each in `users.db`, touched as we
//! deal with them, our notes, mutes and groups for them, our buddies, the figures of
//! their transfers, and who is blocked from what.
//!
//! [`Directory`] is the engine: the API's users directory and blocking calls, and what the
//! network engines ask of it: [`Directory::touch`], [`Directory::is_blocked`], each user's
//! groups, [`Directory::placement`], [`Directory::fetch_placement`],
//! [`Directory::placement_from`] and [`Directory::placement_letting_in`], and watching users,
//! [`Directory::watch`]. [`answers()`] is what a user in those groups is told of this account.
//! [`Users`] answers the API's user calls with it and with what the network says about users.
//! [`StandIn`] is a user made up for a preview, in the groups chosen for them or blocked.
//! [`UserService`] and [`BlockingService`] are the calls the API makes of them. [`Countries`]
//! gives the country of an address.

#![warn(missing_docs)]

mod activity;
mod blocking;
mod blocking_service;
mod blocklist;
mod browse;
mod buddies;
mod country;
mod group_cache;
mod groups;
mod identity;
mod info;
mod interests;
mod known;
mod listing;
mod profile;
mod retention;
mod service;
mod stand_in;
pub(crate) mod store;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod touch;
mod transfers;
mod user_service;
mod users;

pub use blocking::reason_fits;
pub use blocking_service::{BlockImport, BlockingService, Imported};
pub use country::Countries;
pub use groups::{Answer, Answers, Placement, answers, blocked_answers, upload_permitted};
pub use interests::{HATED, LIKED};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::IpAddr;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use api_types::events::{Event, UnblockReason, UserUnblocked};
use api_types::live::LiveFrame;
use api_types::messaging::conversations::ConversationSummary;
use api_types::users::blocking::{Block, BlockScope};
use api_types::users::{KnownUser, MessageCounts, UserEndpoint, UserRemoved, UserSummary};
use cascade::{Loaded, Watcher};
use chrono::{DateTime, Utc};
use reseek_shares::lock;
use soulseek_client::Client;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument, debug, error, info, info_span, warn};

pub use group_cache::{StatusReceived, StatusUnread};
pub use service::{picture_response, picture_tag};
pub use stand_in::StandIn;
pub use store::SCHEMA;
pub use touch::Touch;
pub use user_service::UserService;
pub use users::{Purge, Users};

use blocking::Blocks;
use blocklist::Blocklist;
use buddies::Buddies;
use group_cache::GroupCache;
use identity::Impersonations;
use known::Known;
use reseek_config::{Options, SoulseekInterests};
use reseek_core::events::{EventBus, EventLog};
use reseek_core::live::Live;
use reseek_core::turns::Turns;
use reseek_shares::Shares;
use reseek_shares::db::{Database, DbError, Location};
use store::Stored;
use touch::Toucher;
use transfers::FigureCache;

/// A read of `messaging.db` about a user, by username.
pub type MessagingRead<T> =
  Box<dyn Fn(&str) -> Pin<Box<dyn Future<Output = Result<T, DbError>> + Send>> + Send + Sync>;

/// What the directory reads of `messaging.db`. The messaging engine, which keeps the database,
/// makes them.
pub struct MessagingReads {
  /// the state of our conversation with a user, when there is one
  pub conversation: MessagingRead<Option<ConversationSummary>>,
  /// the counts of our messages with a user, and when the latest was sent
  pub figures: MessagingRead<(MessageCounts, Option<DateTime<Utc>>)>,
  /// when each of our messages with a user was sent, either way, newest first
  pub times: MessagingRead<Vec<DateTime<Utc>>>,
}

/// The option every group is under.
const GROUPS: &str = "transfers.groups";

/// How long a summary is served again without being built anew.
const SUMMARY_FOR: Duration = Duration::from_secs(60);
/// How long the stop waits for statistics being fetched again.
const STOPPING: Duration = Duration::from_secs(5);

/// The users directory and the blocks.
pub struct Directory {
  db: Database,
  transfers: Database,
  /// our conversations with users and what our private messages add up to
  messaging: MessagingReads,
  /// the event log, for when a user was blocked and unblocked
  event_log: Arc<EventLog>,
  /// the Soulseek client, once the network is built
  client: OnceLock<Client>,
  /// the statistics fetched again and the buddies watched in the background, so the stop waits
  /// for them
  tasks: TaskTracker,
  config: Watcher<Options>,
  live: Live,
  events: EventBus,
  /// the shares, told when a user's groups change what they see
  shares: Arc<Shares>,
  /// the country database, for the blocked countries, the groups that go by country and the
  /// countries users are shown in
  countries: Arc<Countries>,
  toucher: Toucher,
  blocks: Blocks,
  /// ticked when who is blocked may have changed otherwise than by a block of ours
  blocks_moved: watch::Sender<()>,
  /// what each user's groups are worked out from
  groups: GroupCache,
  /// the share aliases and groups of `shares.visible_to` warned of as letting no one see the
  /// share through that group
  unknown_share_groups: Mutex<BTreeSet<(String, String)>>,
  /// the groups of `transfers.download.received.from` warned of as not in the configuration
  unknown_sender_groups: Mutex<BTreeSet<String>>,
  figures: FigureCache,
  summaries: Mutex<HashMap<String, CachedSummary>>,
  /// one summary of a user built at a time, from reading the row to caching and pushing it
  summary_turns: Turns,
  /// who has a row, with their country
  known: Known,
  /// our buddies
  buddies: Buddies,
  /// when a request in a buddy's name from another address was last warned of
  impersonations: Impersonations,
  /// the interests the server holds this session, as we told it; held while telling it more,
  /// so a login's send and a change made during it cannot interleave
  interests_told: tokio::sync::Mutex<SoulseekInterests>,
}

/// A user's summary, reused for a minute while the options it was built under stay in effect.
struct CachedSummary {
  at: Instant,
  options: Arc<Loaded<Options>>,
  summary: UserSummary,
}

/// The parts of the daemon the directory uses besides its own database.
pub struct Parts {
  /// `transfers.db`, for what each user's transfers add up to
  pub transfers: Database,
  /// the reads of `messaging.db`, for our conversation with a user and what our private
  /// messages add up to
  pub messaging: MessagingReads,
  /// the event log, for when a user was blocked and unblocked
  pub event_log: Arc<EventLog>,
  /// the configuration, whose blocks, groups and blocklist the directory follows
  pub config: Watcher<Options>,
  /// the event stream, which each user's changes are pushed to
  pub live: Live,
  /// the events the directory raises
  pub events: EventBus,
  /// the shares, whose browse views follow which shares each user sees
  pub shares: Arc<Shares>,
  /// the country database, for the blocked countries, the groups that go by country and the
  /// countries users are shown in
  pub countries: Arc<Countries>,
}

impl Directory {
  /// Opens `users.db` in `location` and loads the blocks, the groups we put users in and the
  /// blocklist file, then starts the touch writer and the follower of the configuration, which
  /// all stop when `shutdown` is canceled.
  pub async fn open(
    location: &Location,
    parts: Parts,
    shutdown: CancellationToken,
  ) -> Result<Arc<Self>, String> {
    let Parts {
      transfers,
      messaging,
      event_log,
      config,
      live,
      events,
      shares,
      countries,
    } = parts;
    let db = Database::open(&store::SCHEMA, location)
      .await
      .map_err(|e| format!("users.db: {e}"))?;
    let (ours, memberships, known, buddies) = db
      .read(|conn| {
        Ok((
          blocking::stored(conn, Utc::now())?,
          store::memberships(conn)?,
          Known::read(conn)?,
          Buddies::read(conn)?,
        ))
      })
      .await
      .map_err(|e| format!("users.db: {e}"))?;
    let options = config.current().values.clone();
    let blocks = Blocks::new(&options, &ours, countries.clone());
    if let Some(path) = blocklist_file(&options) {
      let list = load_blocklist(path.clone())
        .await
        .map_err(|e| format!("blocklist not loaded from {}: {e}", path.display()))?;
      blocks.set_blocklist(Some((path, list)));
    }
    let (toucher, receiver) = Toucher::channel();
    let directory = Arc::new(Self {
      db,
      transfers,
      messaging,
      event_log,
      client: OnceLock::new(),
      tasks: TaskTracker::new(),
      config,
      live,
      events,
      shares,
      countries,
      toucher,
      blocks,
      blocks_moved: watch::Sender::new(()),
      groups: GroupCache::new(memberships),
      unknown_share_groups: Mutex::new(BTreeSet::new()),
      unknown_sender_groups: Mutex::new(BTreeSet::new()),
      figures: FigureCache::default(),
      summaries: Mutex::new(HashMap::new()),
      summary_turns: Turns::default(),
      known,
      buddies,
      impersonations: Impersonations::default(),
      interests_told: tokio::sync::Mutex::new(SoulseekInterests::default()),
    });
    directory.check_share_groups(&options);
    directory.check_sender_groups(&options);
    tokio::spawn(
      directory
        .clone()
        .write_touches(receiver, shutdown.clone())
        .instrument(info_span!("user_touches")),
    );
    tokio::spawn(
      directory
        .clone()
        .follow_configuration(shutdown)
        .instrument(info_span!("user_blocks")),
    );
    Ok(directory)
  }

  /// `users.db`.
  pub fn database(&self) -> &Database {
    &self.db
  }

  /// Takes the Soulseek client the network engines use, once it is built.
  pub fn attach_client(&self, client: Client) {
    if self.client.set(client).is_err() {
      warn!("the client was attached to the users directory already");
    }
  }

  /// Waits, at shutdown, for the statistics being fetched again and the buddies being watched.
  pub async fn stop(&self) {
    self.stop_reading_presence();
    self.tasks.close();
    if tokio::time::timeout(STOPPING, self.tasks.wait())
      .await
      .is_err()
    {
      debug!(
        running = self.tasks.len(),
        "statistics or watches still under way at shutdown"
      );
    }
  }

  /// Whether the configuration blocks `username` by name or pattern; nothing of ours counts.
  pub fn configuration_blocks(&self, username: &str) -> bool {
    self.blocks.configuration_blocks(username)
  }

  /// Takes the countries room member lists gave, as `(username, code)`; only a user with a row
  /// whose country moved is written, and a user without a row is not made one.
  pub async fn countries_seen(&self, countries: Vec<(String, String)>) {
    let countries = self.known.news(countries);
    if countries.is_empty() {
      return;
    }
    let written = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        let mut changed = Vec::new();
        for (username, code) in countries {
          if store::set_country(&tx, &username, &code)? {
            changed.push((username, code));
          }
        }
        tx.commit()?;
        Ok(changed)
      })
      .await;
    match written {
      Ok(changed) => {
        for (username, code) in changed {
          self.known.set_country(&username, code);
          self.changed(&username).await;
        }
      }
      Err(e) => warn!(error = %e, "countries from a room member list not written"),
    }
  }

  /// `username`'s address from the client's cache, never a round trip.
  fn endpoint_of(&self, username: &str) -> Option<UserEndpoint> {
    let endpoint = self.client.get()?.users().cached_address(username)?;
    Some(endpoint.into())
  }

  /// Adds to `user` what is not in `users.db`: their cached address and our conversation with
  /// them.
  async fn with_network_and_conversation(&self, mut user: KnownUser) -> KnownUser {
    user.endpoint = self.endpoint_of(&user.username);
    match (self.messaging.conversation)(&user.username).await {
      Ok(conversation) => user.conversation = conversation,
      Err(e) => warn!(username = user.username, error = %e, "conversation not read for a user"),
    }
    user
  }

  /// Marks that we dealt with `username` now for the reason `touch` gives, storing what came
  /// with it; makes the user's row when there is none, except for a room message, a presence
  /// or statistics, which only fill in a row. The write happens within a second.
  pub async fn touch(&self, username: &str, touch: Touch) {
    // a touch dropped for a full channel is logged where it is dropped
    self.toucher.send(username, touch).await;
  }

  /// Marks that we dealt with `username` for each of `touches` and writes them before
  /// returning, for a caller that answers from the row; says whether the row changed, when
  /// pushing their summary is the caller's.
  async fn touch_now(&self, username: &str, touches: Vec<Touch>) -> bool {
    let now = Utc::now();
    let mut pending = touch::Pending::default();
    for touch in touches {
      pending.fold(touch, now);
    }
    let batch = BTreeMap::from([(username.to_string(), pending)]);
    let reported = self.groups.reported();
    let written = self
      .db
      .write(move |conn| touch::write(conn, &batch, &reported));
    match written.await {
      Ok(changed) if !changed.is_empty() => {
        self.noted(username);
        true
      }
      Ok(_) => false,
      Err(e) => {
        warn!(username, error = %e, "user touches not written");
        false
      }
    }
  }

  /// Whether `username`, connecting from `ip`, is blocked from `scope`, by our block, the
  /// configuration's rules or a group of theirs that blocks from it. Without `ip` the address the
  /// client has cached for the user is checked, so a blocked address counts for messages too.
  pub fn is_blocked(&self, username: &str, ip: Option<IpAddr>, scope: BlockScope) -> bool {
    let ip = ip.or_else(|| self.cached_address(username));
    self.blocks.is_blocked(username, ip, scope) || self.group_blocks(username, ip, scope)
  }

  /// Whether a group `username`, at `ip` or else their last known address, is in blocks them from
  /// `scope`. Worked out anew from what is known now, never remembered, so it follows their
  /// groups as they move. The groups are not looked at while no group blocks from `scope`, and the
  /// address only when a country decides.
  fn group_blocks(&self, username: &str, ip: Option<IpAddr>, scope: BlockScope) -> bool {
    if !self.blocks.groups_block(scope) {
      return false;
    }
    let facts = self.groups.facts(username).unwrap_or_default();
    let buddy = self.buddy(username).is_some();
    let options = self.config.current();
    groups::group_blocks(&options.values, scope, &facts, buddy, || {
      let address = ip
        .or_else(|| self.cached_address(username))
        .or(facts.address)?;
      self.countries.of(address)
    })
  }

  /// Ticks whenever who is blocked from what may have changed otherwise than by a block of ours,
  /// which raises events of its own: after a change of the configuration, and after a user's
  /// groups moved while a group blocks its members.
  pub fn blocks_moved(&self) -> watch::Receiver<()> {
    self.blocks_moved.subscribe()
  }

  /// Ticks [`Directory::blocks_moved`] for a move of a user's groups, which can change a block only
  /// while a group blocks its members.
  fn groups_moved(&self) {
    if self.blocks.groups_block_any() {
      self.blocks_moved.send_replace(());
    }
  }

  /// Whether a block made through the API, not the configuration, blocks `username` from
  /// `scope`.
  pub fn blocked_through_api(&self, username: &str, scope: BlockScope) -> bool {
    self.blocks.ours_blocks(username, scope)
  }

  /// Whether a remembered answer, or a group of theirs by what is known now, says `username` is
  /// blocked from `scope`. The server is asked nothing and the configuration's rules are not
  /// worked out, so a user without a remembered answer is otherwise taken as not blocked.
  pub fn remembers_blocked(&self, username: &str, scope: BlockScope) -> bool {
    self.blocks.remembers_blocked(username, scope) || self.group_blocks(username, None, scope)
  }

  /// Whether a group the server's word can put users in blocks from `scope`, so whether that word
  /// is worth having before checking a block from it.
  pub fn server_decides_block(&self, scope: BlockScope) -> bool {
    if !self.blocks.groups_block(scope) {
      return false;
    }
    let options = self.config.current();
    let groups = &options.values.transfers.groups;
    groups
      .values()
      .any(|group| group.blocks(scope) && groups::decided_by_server(group))
  }

  /// The row of `username` and the block that applies to them.
  async fn stored(&self, username: &str) -> Result<(Option<Stored>, Option<Block>), DbError> {
    let name = username.to_string();
    let now = Utc::now();
    let (row, ours) = self
      .db
      .read(move |conn| {
        let row = store::get(conn, &name)?;
        let ours = blocking::stored_of(conn, &name)?;
        Ok((row, ours))
      })
      .await?;
    let ours = ours.filter(|b| blocking::stands(b.expires_at, now));
    let block = ours.or_else(|| {
      self
        .blocks
        .configuration_blocks(username)
        .then(|| blocking::configured(username))
    });
    Ok((row, block))
  }

  /// `username`'s summary, built from what is stored now and cached. Summaries of one user are
  /// built one at a time, so each reads the row after the one before was cached, and one read
  /// before a change is never cached after it.
  async fn summary_of(
    &self,
    username: &str,
  ) -> Result<UserSummary, reseek_core::error::ServiceError> {
    let _turn = self.summary_turns.take(username).await;
    self.build_summary(username).await
  }

  /// `username`'s summary from what is stored now, cached; for a caller holding their turn.
  async fn build_summary(
    &self,
    username: &str,
  ) -> Result<UserSummary, reseek_core::error::ServiceError> {
    let internal = reseek_core::error::ServiceError::internal;
    let (row, block) = self.stored(username).await.map_err(internal)?;
    let figures = self
      .figures
      .get(&self.transfers, &self.messaging, username)
      .await
      .map_err(internal)?;
    let config = self.config.current();
    let user = self.known_user(&config.values, username, row.as_ref(), block);
    let user = self.with_network_and_conversation(user).await;
    let summary = profile::summary(user, row.as_ref(), &figures);
    let mut summaries = lock(&self.summaries);
    summaries.retain(|_, cached| cached.at.elapsed() < SUMMARY_FOR);
    summaries.insert(
      username.to_string(),
      CachedSummary {
        at: Instant::now(),
        options: config,
        summary: summary.clone(),
      },
    );
    Ok(summary)
  }

  /// The country of `username`: the server's word, kept with their row, else the country
  /// database's for the address known for them. Read from memory.
  pub fn country_of(&self, username: &str) -> Option<String> {
    self
      .known
      .country(username)
      .or_else(|| self.country_at(self.address_known(username)?))
  }

  /// The address known for `username` without asking the server: the one the client has cached,
  /// else the last the server reported in this run.
  pub(crate) fn address_known(&self, username: &str) -> Option<IpAddr> {
    self
      .cached_address(username)
      .or_else(|| self.groups.facts(username)?.address)
  }

  fn cached_address(&self, username: &str) -> Option<IpAddr> {
    let endpoint = self.client.get()?.users().cached_address(username)?;
    Some(endpoint.ip())
  }

  /// What the directory holds about `username`, whose row is `row` when they have one and whom
  /// `block` applies to.
  fn known_user(
    &self,
    options: &Options,
    username: &str,
    row: Option<&Stored>,
    block: Option<Block>,
  ) -> KnownUser {
    // the client forgets an address within minutes, and a country shown once is to stay
    if let Some(address) = self.cached_address(username) {
      self.groups.keep_address(username, address);
    }
    let facts = self.facts_shown(username, row);
    let placement = self.placement_of(options, username, &facts);
    let country = self.country_of(username);
    let privileged = facts.privileged;
    profile::known(
      options, username, row, country, block, privileged, placement,
    )
  }

  /// The country of `address` in the country database, `None` when it does not say or is off.
  pub fn country_at(&self, address: IpAddr) -> Option<String> {
    self.countries.of(address)
  }

  /// Pushes `username`'s summary after their row or block changed; they have a row now.
  async fn changed(&self, username: &str) {
    self.noted(username);
    self.push(username).await;
  }

  /// `username`'s row changed, so they have one and what was built from it before is dropped;
  /// pushing their summary is the caller's.
  fn noted(&self, username: &str) {
    self.known.added(username);
    self.forget(username);
  }

  /// Pushes `username`'s summary as it is now. Built and pushed in the user's turn, so of two
  /// pushes the later one carries the newer row.
  async fn push(&self, username: &str) {
    let _turn = self.summary_turns.take(username).await;
    match self.build_summary(username).await {
      Ok(summary) => self
        .live
        .publish(LiveFrame::UsersUpdated(Box::new(summary))),
      Err(e) => warn!(username, error = ?e, "user change not pushed"),
    }
  }

  /// Pushes that `username` left the directory.
  fn removed(&self, username: &str) {
    self.known.removed(username);
    self.forget(username);
    self.live.publish(LiveFrame::UsersRemoved(UserRemoved {
      username: username.to_string(),
    }));
  }

  /// Drops the summary and figures of `username` after our conversation with them changed,
  /// once a summary being built meanwhile is cached, so one read before the change is not kept.
  pub async fn conversation_changed(&self, username: &str) {
    let _turn = self.summary_turns.take(username).await;
    self.forget(username);
  }

  /// Forgets what is cached about `username`.
  fn forget(&self, username: &str) {
    self.figures.forget(username);
    lock(&self.summaries).remove(username);
  }

  /// Writes the touches as they come, pushing the users whose row changed, and forgets the
  /// users asked for in order with them: a forgotten user's row is deleted, and when there was
  /// one, their touches gathered before the forget go with it.
  async fn write_touches(
    self: Arc<Self>,
    mut receiver: tokio::sync::mpsc::Receiver<touch::Queued>,
    shutdown: CancellationToken,
  ) {
    while let Some(gathered) = touch::gather(&mut receiver, &shutdown).await {
      let touch::Gathered { mut batch, forget } = gathered;
      let count = batch.len();
      let forgotten = forget.as_ref().map(|forget| forget.username.clone());
      let reported = self.groups.reported();
      // the forget is answered from its own delete, which commits alone, so a batch that fails
      // after it does not undo a forget that happened
      let written = self.db.write(move |conn| {
        let deleted = forgotten.as_ref().map(|username| {
          let deleted = store::delete(conn, username).map_err(|e| e.to_string())?;
          if deleted {
            batch.remove(username);
          }
          Ok(deleted)
        });
        let written = touch::write(conn, &batch, &reported).map_err(|e| e.to_string());
        Ok((deleted, written))
      });
      let (deleted, written) = match written.await {
        Ok(done) => done,
        Err(e) => {
          // nothing ran: the forget changed nothing and the batch is not written
          let message = e.to_string();
          (forget.is_some().then(|| Err(message.clone())), Err(message))
        }
      };
      if let (Some(forget), Some(deleted)) = (forget, deleted) {
        // a forget whose caller went away is done all the same
        let _ = forget.done.send(deleted);
      }
      let changed = written.unwrap_or_else(|e| {
        warn!(users = count, error = %e, "user touches not written");
        Vec::new()
      });
      for username in changed {
        self.changed(&username).await;
      }
    }
  }

  /// Removes the blocks that expired, raising `UserUnblocked` for each, and forgets the
  /// remembered answers past their time.
  pub async fn expire_blocks(&self) {
    self.blocks.forget_stale();
    let now = Utc::now();
    let expired = {
      let _changing = self.blocks.changing().await;
      let expired = match self.db.write(move |conn| blocking::expire(conn, now)).await {
        Ok(expired) => expired,
        Err(e) => {
          warn!(error = %e, "expired blocks not removed");
          return;
        }
      };
      for username in &expired {
        self.blocks.unset(username);
      }
      expired
    };
    for username in expired {
      info!(username, "block expired");
      self.events.raise(Event::UserUnblocked(UserUnblocked {
        version: 0,
        username: username.clone(),
        reason: UnblockReason::Expired,
        by: None,
      }));
      self.changed(&username).await;
    }
  }

  /// Forgets the users not seen for `retention.users` that have nothing of ours; returns how
  /// many.
  pub async fn forget_unseen(&self) -> Result<usize, DbError> {
    let Some(age) = self.config.current().values.retention.users else {
      return Ok(0);
    };
    // an age too long for chrono forgets no one, as the earliest time stored bounds it
    let age = chrono::Duration::from_std(age).unwrap_or(chrono::Duration::MAX);
    let before = reseek_shares::db::shifted(Utc::now(), -age);
    let pruned = self
      .db
      .write(move |conn| retention::prune(conn, before))
      .await?;
    let count = pruned.len();
    for username in pruned {
      self.removed(&username);
    }
    Ok(count)
  }

  /// Warns of each share listed in `shares.visible_to` for a group no one can see it through,
  /// when it comes to be listed so, and says so when it no longer is.
  fn check_share_groups(&self, options: &Options) {
    let now = groups::unknown_share_groups(options);
    let mut before = lock(&self.unknown_share_groups);
    for (alias, group) in now.difference(&before) {
      warn!(
        alias,
        group,
        "a share in shares.visible_to is shown to a group the configuration does not have, or to \
         default; no one sees it through that group"
      );
    }
    for (alias, group) in before.difference(&now) {
      info!(
        alias,
        group, "a share in shares.visible_to no longer names that group"
      );
    }
    *before = now;
  }

  /// Warns of each group in `transfers.download.received.from` the configuration does not have,
  /// when it comes to be listed, and says so when it no longer is: no one sends files through it.
  fn check_sender_groups(&self, options: &Options) {
    let now = groups::unknown_sender_groups(options);
    let mut before = lock(&self.unknown_sender_groups);
    for group in now.difference(&before) {
      warn!(
        group,
        "transfers.download.received.from names a group the configuration does not have; no \
         one may send files through it"
      );
    }
    for group in before.difference(&now) {
      info!(
        group,
        "transfers.download.received.from no longer names that group"
      );
    }
    *before = now;
  }

  /// Takes every configuration change: the blocking rules are compiled again, the blocklist file
  /// read again when its settings changed, the shares' groups checked, the server told what
  /// changed in our interests, [`Directory::blocks_moved`] ticked, and the cached summaries
  /// dropped, since groups may have moved.
  async fn follow_configuration(self: Arc<Self>, shutdown: CancellationToken) {
    let mut changes = self.config.changes();
    loop {
      let change = tokio::select! {
        () = shutdown.cancelled() => return,
        change = changes.recv() => change,
      };
      match change {
        Ok(change) => {
          let options = &change.current.values;
          self.blocks.configure(options);
          self.check_share_groups(options);
          // the rules say who is in each group, and so who sees the shares shown to it
          if change.changed.iter().any(|key| key.starts_with(GROUPS)) {
            self.shares.forget_browse_views();
          }
          self.check_sender_groups(options);
          if change
            .changed
            .iter()
            .any(|key| key.starts_with("blocking.blocklist."))
          {
            self.reload_blocklist(options).await;
          }
          if change
            .changed
            .iter()
            .any(|key| key == LIKED || key == HATED)
          {
            self.interests_changed().await;
          }
        }
        Err(RecvError::Lagged(missed)) => {
          debug!(
            missed,
            "configuration changes missed; taking the current values"
          );
          let options = self.config.current().values.clone();
          self.blocks.configure(&options);
          self.check_share_groups(&options);
          self.shares.forget_browse_views();
          self.check_sender_groups(&options);
          self.reload_blocklist(&options).await;
          self.interests_changed().await;
        }
        Err(RecvError::Closed) => return,
      }
      self.blocks_moved.send_replace(());
      lock(&self.summaries).clear();
    }
  }

  /// Reads the blocklist file again; a failure keeps the list loaded before.
  async fn reload_blocklist(&self, options: &Options) {
    let Some(path) = blocklist_file(options) else {
      self.blocks.set_blocklist(None);
      return;
    };
    match load_blocklist(path.clone()).await {
      Ok(list) => self.blocks.set_blocklist(Some((path, list))),
      Err(e) => error!(
        path = %path.display(),
        error = e,
        "blocklist not reloaded; the list loaded before stays"
      ),
    }
  }
}

/// The blocklist file to load, when the blocklist is on.
fn blocklist_file(options: &Options) -> Option<PathBuf> {
  let blocklist = &options.blocking.blocklist;
  blocklist.enabled.then(|| blocklist.file.clone()).flatten()
}

/// Reads the blocklist file at `path` on a blocking thread, logging what it holds and how long
/// it took.
async fn load_blocklist(path: PathBuf) -> Result<Blocklist, String> {
  let started = Instant::now();
  tokio::task::spawn_blocking(move || {
    let list = Blocklist::load(&path)?;
    info!(
      count = list.count(),
      path = %path.display(),
      ms = started.elapsed().as_millis() as u64,
      "blocklist loaded"
    );
    Ok(list)
  })
  .await
  .map_err(|e| e.to_string())?
}
