//! What the server last said of each user, kept in memory so each user's groups are known at
//! once wherever they are asked: whether the server calls them privileged, their presence and
//! their statistics with when they came, their address, and the groups we put them in. A user
//! enters on a fetch, a watch or the server's list of privileged users, and every user we put in
//! a group is loaded at startup. Those in no group of ours, not privileged, not watched and not
//! in the upload queue leave once more than [`KEPT`] of them are known, the ones read or changed
//! longest ago first, so names a peer makes up do not pile up; a user the queue holds whom the
//! cache does not know is asked about again. What the server pushes on its own is taken only
//! for users known already. Whatever it says that moves the groups a user with a row is shown
//! in pushes their summary.
//!
//! The server pushes a watched user's presence, never their statistics, so those are asked for
//! again when the presence changes on its own, when a user's page is opened or a transfer with
//! them starts, and when a group is worked out from statistics older than four hours. Watching a
//! user takes one turn per user, so a burst of uploads from one user watches them once. The end
//! of a server session forgets which users the server was watching for us, not what it said.

use soulseek_client::soulseek_proto;
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{
  Arc, Mutex, MutexGuard, OnceLock, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard,
};
use std::time::Duration;

use api_types::state::UserStatistics;
use api_types::users::blocking::BlockScope;
use api_types::users::{CachedUser, StatisticsSnapshot, UserPresence, UserStatus};
use chrono::Utc;
use reseek_shares::LogLimiter;
use reseek_shares::lock;
use soulseek_client::{Client, Error as ClientError, ErrorKind};
use soulseek_proto::server::UserStats;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, debug, trace, warn};

use super::groups::{self, Facts, Placement};
use super::store::Stored;
use super::{Directory, Touch};
use reseek_config::Options;
use reseek_core::turns::{Turn, Turns, Waiting};

/// How old a user's statistics may be when their group is worked out before they are asked
/// for again.
const STALE: Duration = Duration::from_secs(4 * 3600);

/// How many users the cache keeps that it may forget. A user we put in a group, one the server
/// calls privileged, one it watches for us and one the upload queue holds are kept however
/// many there are; the queue bounds how many users it holds.
const KEPT: usize = 10_000;

/// Lists the users the upload queue holds now, waiting or uploading.
pub type Queued = Box<dyn Fn() -> Vec<String> + Send + Sync>;

static REFETCH_FAILED: LogLimiter = LogLimiter::new();
/// Searchers whose statistics were not fetched, who can be anyone on the network.
static SEARCHER_UNKNOWN: LogLimiter = LogLimiter::new();

/// What is known of one user, and when it was last read or changed, by the cache's clock.
struct Entry {
  facts: Facts,
  used: AtomicU64,
}

impl Entry {
  fn new(facts: Facts, used: u64) -> Self {
    Self {
      facts,
      used: AtomicU64::new(used),
    }
  }
}

/// Every user known, and when the cache is trimmed next.
struct Entries {
  by_user: HashMap<String, Entry>,
  /// how many users past which the cache is trimmed
  trim_past: usize,
}

impl Default for Entries {
  fn default() -> Self {
    Self {
      by_user: HashMap::new(),
      trim_past: KEPT,
    }
  }
}

/// What the server last said of each user known, with the groups we put them in, by user, and
/// the users it watches for us. It is shared with the database writes that make a user's row,
/// which start the row with it.
#[derive(Clone, Default)]
pub struct Reported {
  entries: Arc<RwLock<Entries>>,
  /// the users the server watches for us in this session, whose presence it keeps current
  watched: Arc<Mutex<HashSet<String>>>,
  /// counts every read and change, so each entry says how recently it was used
  clock: Arc<AtomicU64>,
  /// the users the upload queue holds, once the upload engine is built
  queued: Arc<OnceLock<Queued>>,
}

impl Reported {
  /// What is known of `username`, when anything is.
  pub fn of(&self, username: &str) -> Option<Facts> {
    let entries = self.read();
    let entry = entries.by_user.get(username)?;
    entry.used.store(self.tick(), Ordering::Relaxed);
    Some(entry.facts.clone())
  }

  /// What a row made now for `username` starts with: their statistics, which carry the time
  /// they were given, and their presence and privileges only while the server watches them,
  /// as only then does it keep them current. Decided with the watched users held.
  pub fn for_new_row(&self, username: &str) -> Option<Facts> {
    let watched = lock(&self.watched);
    let mut facts = self.of(username)?;
    if !watched.contains(username) {
      facts.presence = None;
    }
    Some(facts)
  }

  /// Changes what is known of `username` with `change`, making their entry when `create` or
  /// when it exists; returns whether there was one to change.
  pub fn update(&self, username: &str, create: bool, change: impl FnOnce(&mut Facts)) -> bool {
    // every change is made whole before the lock is let go
    let mut entries = self.write();
    let used = self.tick();
    match entries.by_user.get_mut(username) {
      Some(entry) => {
        change(&mut entry.facts);
        *entry.used.get_mut() = used;
      }
      None if create => {
        let mut facts = Facts::default();
        change(&mut facts);
        let entry = Entry::new(facts, used);
        entries.by_user.insert(username.to_string(), entry);
        if entries.by_user.len() > entries.trim_past {
          drop(entries);
          self.trim();
        }
      }
      None => return false,
    }
    true
  }

  /// Forgets the users read or changed longest ago among those the cache may forget, down to
  /// nine tenths of [`KEPT`], and trims again a tenth of [`KEPT`] later. Reads the queue's users
  /// before taking any lock of the cache's, as the queue looks up groups here with its own lock
  /// held, then takes the watched users before the entries, in the order
  /// [`Reported::for_new_row`] does.
  fn trim(&self) {
    let queued: HashSet<String> = self
      .queued
      .get()
      .map_or_else(HashSet::new, |users| users().into_iter().collect());
    let watched = lock(&self.watched);
    let mut entries = self.write();
    let mut forgettable: Vec<(u64, String)> = entries
      .by_user
      .iter()
      .filter(|(username, entry)| {
        !entry.facts.privileged
          && entry.facts.memberships.is_empty()
          && !watched.contains(*username)
          && !queued.contains(*username)
      })
      .map(|(username, entry)| (entry.used.load(Ordering::Relaxed), username.clone()))
      .collect();
    let keep = KEPT - KEPT / 10;
    if forgettable.len() > keep {
      let over = forgettable.len() - keep;
      forgettable.sort_unstable();
      for (_, username) in &forgettable[..over] {
        entries.by_user.remove(username);
      }
      debug!(
        forgotten = over,
        kept = entries.by_user.len(),
        "users cache trimmed"
      );
    }
    entries.trim_past = entries.by_user.len() + KEPT / 10;
  }

  fn tick(&self) -> u64 {
    self.clock.fetch_add(1, Ordering::Relaxed)
  }

  fn read(&self) -> RwLockReadGuard<'_, Entries> {
    self.entries.read().unwrap_or_else(PoisonError::into_inner)
  }

  fn write(&self) -> RwLockWriteGuard<'_, Entries> {
    self.entries.write().unwrap_or_else(PoisonError::into_inner)
  }
}

/// What the server last said of every user known, and the users the server watches for us.
#[derive(Default)]
pub struct GroupCache {
  /// what the server said, and the users it watches for us
  facts: Reported,
  /// the users whose watch is on its way to the server, each with whether they were forgotten
  /// by hand since it was asked for, so its answer does not watch them; taken with `watched`
  /// held
  pub(super) asking: Mutex<HashMap<String, bool>>,
  /// the watched users watched for their uploads alone, unwatched once the last ends; taken with
  /// `watched` held
  for_uploads: Mutex<HashSet<String>>,
  /// one watch of a user at a time
  watching: Turns,
  /// how many watches of each user completed while another caller waited for their turn, so
  /// that caller knows; a user's count goes once nobody waits
  pub(super) watches: Mutex<HashMap<String, u64>>,
  /// the users whose statistics are being asked for again
  refetching: Mutex<HashSet<String>>,
  /// the presence of each buddy as we knew it when a server session ended, until a status of
  /// theirs arrives in the next
  missed: Mutex<HashMap<String, UserPresence>>,
  /// canceled to stop asking the watched users' status again after a loss of client events
  presence_again: Mutex<CancellationToken>,
  /// held while the groups we put users in change, from the rows to the memberships here, so of
  /// two changes made at once the rows and the memberships keep the same one
  regrouping: tokio::sync::Mutex<()>,
}

impl GroupCache {
  /// The cache knowing the groups `memberships` puts users in, each as the user and the group.
  pub fn new(memberships: impl IntoIterator<Item = (String, String)>) -> Self {
    let mut entries = Entries::default();
    for (username, group) in memberships {
      let entry = entries
        .by_user
        .entry(username)
        .or_insert_with(|| Entry::new(Facts::default(), 0));
      entry.facts.memberships.push(group);
    }
    Self {
      facts: Reported {
        entries: Arc::new(RwLock::new(entries)),
        ..Reported::default()
      },
      ..Self::default()
    }
  }

  /// What is known of `username`, when anything is.
  pub fn facts(&self, username: &str) -> Option<Facts> {
    self.facts.of(username)
  }

  /// Keeps `address` for `username`, when anything is known of them.
  pub fn keep_address(&self, username: &str, address: IpAddr) {
    self.facts.update(username, false, |facts| {
      facts.address = Some(address);
    });
  }

  /// What is known of every user, for the writes that make a row.
  pub fn reported(&self) -> Reported {
    self.facts.clone()
  }

  /// Changes what is known of `username` with `change`, making their entry when `create` or
  /// when it exists; returns whether there was one to change.
  fn update(&self, username: &str, create: bool, change: impl FnOnce(&mut Facts)) -> bool {
    self.facts.update(username, create, change)
  }

  fn watched(&self) -> MutexGuard<'_, HashSet<String>> {
    lock(&self.facts.watched)
  }

  /// In line for `username`'s watch, with the count of their watches completed while others
  /// waited as it is then.
  fn line_up<'a>(&'a self, username: &'a str) -> (WatchTurn<'a>, Option<u64>) {
    // in line and the count read under its lock, under which the last place to end drops it
    let watches = lock(&self.watches);
    let turn = WatchTurn::line_up(self, username);
    (turn, watches.get(username).copied())
  }

  /// How many watches of `username` completed while others waited for their turn; `None` when
  /// nobody does.
  fn watch_count(&self, username: &str) -> Option<u64> {
    lock(&self.watches).get(username).copied()
  }

  /// Waits until no other change to the groups we put users in runs, and holds off the next one
  /// until it is dropped.
  pub async fn regrouping(&self) -> tokio::sync::MutexGuard<'_, ()> {
    self.regrouping.lock().await
  }
}

/// Why a user is watched, as far as when the watch ends goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reason {
  /// their uploads alone: the watch ends with the last of them
  Uploads,
  /// anything else, which keeps them watched for the session
  Kept,
}

/// Why a user's status was not read.
#[derive(Debug)]
pub enum StatusUnread {
  /// the server was not asked, or did not answer
  Client(ClientError),
  /// the server gave a presence the protocol does not name, as said
  Unnamed(String),
}

impl From<ClientError> for StatusUnread {
  fn from(error: ClientError) -> Self {
    Self::Client(error)
  }
}

impl std::fmt::Display for StatusUnread {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Client(error) => error.fmt(f),
      Self::Unnamed(message) => f.write_str(message),
    }
  }
}

/// What [`Directory::forget_watched`] took away, for [`Directory::unforget_watched`] to put back.
#[derive(Clone, Copy, Debug)]
pub struct Unwatched {
  /// the user was watched
  pub was: bool,
  /// the watch on its way was marked forgotten already
  marked: bool,
}

/// A watch of one user on its way to the server, from just before it is asked for until its
/// answer is taken or it fails; a forget meanwhile marks it.
struct Asking<'a> {
  groups: &'a GroupCache,
  username: String,
}

impl<'a> Asking<'a> {
  fn new(groups: &'a GroupCache, username: &str) -> Self {
    lock(&groups.asking).insert(username.to_string(), false);
    Self {
      groups,
      username: username.to_string(),
    }
  }

  /// Whether the user was forgotten since the watch was asked for.
  fn forgotten(&self) -> bool {
    lock(&self.groups.asking)
      .get(&self.username)
      .copied()
      .unwrap_or(false)
  }
}

impl Drop for Asking<'_> {
  fn drop(&mut self) {
    lock(&self.groups.asking).remove(&self.username);
  }
}

/// A caller's place for one user's watch, in line and then holding the turn. It counts the
/// watches completed under it for the callers waiting, and once it ends, taken or not, drops the
/// user's count when nobody else holds or waits.
struct WatchTurn<'a> {
  groups: &'a GroupCache,
  username: &'a str,
  waiting: Option<Waiting>,
  turn: Option<Turn>,
}

impl<'a> WatchTurn<'a> {
  /// In line for `username`'s watch.
  fn line_up(groups: &'a GroupCache, username: &'a str) -> Self {
    Self {
      groups,
      username,
      waiting: Some(groups.watching.wait(username)),
      turn: None,
    }
  }

  /// Waits for the turn.
  async fn take(&mut self) {
    if let Some(waiting) = self.waiting.take() {
      self.turn = Some(waiting.take().await);
    }
  }

  /// The watch made under this turn completed: counted when someone waits for the turn.
  fn completed(&self) {
    let mut watches = lock(&self.groups.watches);
    if self.waited_for() {
      *watches.entry(self.username.to_string()).or_default() += 1;
    }
  }

  /// Whether someone waits for the turn held.
  fn waited_for(&self) -> bool {
    self.turn.as_ref().is_some_and(|turn| !turn.alone())
  }
}

impl Drop for WatchTurn<'_> {
  fn drop(&mut self) {
    // the place goes and the count with it in one step, as one lining up reads the count
    let mut watches = lock(&self.groups.watches);
    drop((self.turn.take(), self.waiting.take()));
    if !self.groups.watching.held(self.username) {
      watches.remove(self.username);
    }
  }
}

/// What a status the server sent tells beside itself.
pub struct StatusReceived {
  /// the server watches the user for us, so the status is theirs to touch their row with
  pub watched: bool,
  /// the user's presence before it, when it was known in this server session
  pub previous: Option<UserPresence>,
  /// it moved the groups of a watched user with a row, whose summary the touch pushes, or may
  /// have: the reply to our own ask, which the asker may have taken first
  moved: bool,
}

/// Statistics as the server said them, now.
fn snapshot(stats: &UserStats) -> StatisticsSnapshot {
  StatisticsSnapshot {
    statistics: statistics(stats),
    updated_at: Utc::now(),
  }
}

fn statistics(stats: &UserStats) -> UserStatistics {
  UserStatistics {
    upload_speed: stats.average_speed,
    directory_count: stats.directory_count,
    file_count: stats.file_count,
    upload_count: stats.upload_count.into(),
  }
}

/// Whether any group of `options` goes by country.
fn by_country(options: &Options) -> bool {
  let mut groups = options.transfers.groups.values();
  groups.any(|group| !group.countries.is_empty())
}

impl Directory {
  /// What the groups `username`, whose row is `stored` when they have one, is shown in are worked
  /// out from: what the server said of them in this run, as the upload engine and the shares have
  /// it, else what their row kept from before, the last we knew; the engine itself knows
  /// nothing of such a user until it asks the server. The groups we put them in are their row's,
  /// which a change writes first.
  pub(super) fn facts_shown(&self, username: &str, stored: Option<&Stored>) -> Facts {
    let cached = self.groups.facts(username).unwrap_or_default();
    let mut facts = if cached.heard() {
      cached
    } else {
      Facts {
        address: cached.address,
        ..stored.map(Facts::of).unwrap_or_default()
      }
    };
    if let Some(stored) = stored {
      facts.memberships.clone_from(&stored.groups);
    }
    facts
  }

  /// The groups `username` is shown in by `facts`.
  pub(super) fn placement_of(&self, options: &Options, username: &str, facts: &Facts) -> Placement {
    let buddy = self.buddy(username).is_some();
    let country = self.country_grouped_by(options, facts.address);
    groups::place(options, facts, buddy, country.as_deref())
  }

  /// The country of `address` in the country database, `None` without looking when no group of
  /// `options` goes by it.
  pub(super) fn country_grouped_by(
    &self,
    options: &Options,
    address: Option<IpAddr>,
  ) -> Option<String> {
    let address = address.filter(|_| by_country(options))?;
    self.countries.of(address)
  }

  /// [`Directory::placement_of`] for a user with a row.
  pub(super) fn placement_shown(&self, options: &Options, stored: &Stored) -> Placement {
    let facts = self.facts_shown(&stored.username, Some(stored));
    self.placement_of(options, &stored.username, &facts)
  }

  /// The groups `username` is in by what is known now, without waiting for anyone; statistics
  /// older than four hours are asked for again meanwhile.
  pub fn placement(self: &Arc<Self>, username: &str) -> Placement {
    self.placed(username, None, false)
  }

  /// [`Directory::placement`], with the country's groups those of the address `at`.
  pub fn placement_at(self: &Arc<Self>, username: &str, at: IpAddr) -> Placement {
    self.placed(username, Some(at), false)
  }

  /// [`Directory::placement`], with the country's groups those of the address `from` when given,
  /// also asking again for the statistics of a user the cache does not know when the upload queue
  /// holds them, `queued`.
  fn placed(self: &Arc<Self>, username: &str, from: Option<IpAddr>, queued: bool) -> Placement {
    let known = self.groups.facts(username);
    let stale = known
      .as_ref()
      .and_then(|facts| facts.statistics.as_ref())
      .is_some_and(|s| {
        (Utc::now() - s.updated_at)
          .to_std()
          .is_ok_and(|age| age > STALE)
      });
    if stale || (queued && known.is_none()) {
      self.refetch_statistics(username);
    }
    let buddy = self.buddy(username).is_some();
    let facts = known.unwrap_or_default();
    let options = &self.config.current().values;
    let country = self.country_grouped_by(options, from.or(facts.address));
    groups::place(options, &facts, buddy, country.as_deref())
  }

  /// The group whose queue `username`, whom the upload queue holds, waits in, by what is known
  /// now, without waiting for anyone.
  pub fn queue_group(self: &Arc<Self>, username: &str) -> String {
    self.placed(username, None, true).queue
  }

  /// The group whose speed limit the uploads of `username`, whom the upload queue holds, count
  /// against, by what is known now, without waiting for anyone.
  pub fn speed_group(self: &Arc<Self>, username: &str) -> String {
    self.placed(username, None, true).speed
  }

  /// Keeps the users `queued` lists, those the upload queue holds, in the cache however many
  /// others it forgets.
  pub fn keep_queued(&self, queued: Queued) {
    if self.groups.facts.queued.set(queued).is_err() {
      warn!("the upload queue was attached to the users cache already");
    }
  }

  /// The groups `username` is in, after asking the server for their statistics and their
  /// status when it has said neither yet, or always with `force`; asking makes their row. A
  /// question that fails is logged and what is known stands, so a user who could not be asked
  /// about is in no group by the server's word.
  pub async fn fetch_placement(
    self: &Arc<Self>,
    client: &Client,
    username: &str,
    force: bool,
  ) -> Placement {
    self
      .asked_placement(client, username, None, force, true)
      .await
  }

  /// The groups that decide a request in `username`'s name from `from`: theirs as
  /// [`Directory::fetch_placement`] has them when the request counts as theirs, else a
  /// stranger's; either way in the groups of the country of `from`. While a group goes by country
  /// the server is also asked for their address, which places their uploads from then on.
  pub async fn placement_from(
    self: &Arc<Self>,
    client: &Client,
    username: &str,
    from: IpAddr,
  ) -> Placement {
    let placement = self
      .asked_placement(client, username, Some(from), false, true)
      .await;
    let by_name = placement.goes_by_name();
    let by_country = by_country(&self.config.current().values);
    // asked once for both, as the client keeps no answer for a user without an address
    let reported = if by_name || by_country {
      self.reported_address(username).await
    } else {
      None
    };
    let confirmed = || {
      let at = reported?;
      self.confirming(username, at, Some(from))
    };
    if !by_name || confirmed().is_some() {
      placement
    } else {
      self.stranger(from)
    }
  }

  /// Asks the server for the statistics of `username`, whose search finds a file, when they are not
  /// known and a group those can put them in either blocks from searches or uploads or is told
  /// figures of its own in search answers. Their row is not made: everyone whose search finds a
  /// file is no one to know. Their status is not asked for: the server lists the privileged users
  /// itself.
  pub async fn know_searcher(&self, client: &Client, username: &str) {
    let options = self.config.current();
    let shares_matter = options.values.transfers.groups.values().any(|group| {
      let told = &group.answers;
      group.shares_fewer_than.is_set()
        && (told.free_slot.is_some()
          || told.queue_length.is_some()
          || told.upload_speed.is_some()
          || group.blocks(BlockScope::Searches)
          || group.blocks(BlockScope::Uploads))
    });
    let shares_known = || {
      let facts = self.groups.facts(username);
      facts.is_some_and(|facts| facts.statistics.is_some())
    };
    if shares_matter
      && !shares_known()
      && let Err(e) = self.statistics_reported(client, username).await
      && let Some(suppressed) = SEARCHER_UNKNOWN.allow()
    {
      warn!(username, suppressed, error = %e, "statistics of a searcher not fetched");
    }
  }

  /// The groups that decide what the answer to a search of `username`'s, bound for `to`, says of
  /// this account: theirs when `to` counts as theirs, else a stranger's, by what is known.
  /// [`Directory::know_searcher`] first has the statistics a group needs.
  pub async fn placement_searching(self: &Arc<Self>, username: &str, to: IpAddr) -> Placement {
    let placement = self.placed(username, Some(to), false);
    if self.counts_as(username, &placement, to).await {
      placement
    } else {
      self.stranger(to)
    }
  }

  /// The groups `username` would be answered by if they asked now, with the address known for them:
  /// the server is asked for both while logged in, without making their row, since a preview is no
  /// reason to know a user. Logged out, what is known decides.
  pub async fn placement_previewed(
    self: &Arc<Self>,
    client: &Client,
    username: &str,
  ) -> (Placement, Option<IpAddr>) {
    if client.username().is_none() {
      let at = self.address_known(username);
      return (self.placed(username, at, false), at);
    }
    let at = self
      .reported_address(username)
      .await
      .or_else(|| self.address_known(username));
    let placement = self
      .asked_placement(client, username, at, false, false)
      .await;
    (placement, at)
  }

  /// The groups `username`, asking from `from`, is in, to let them in when they are in any of
  /// `allowed`. When what is known puts them in none of those and the server's word could, it is
  /// asked first as [`Directory::fetch_placement`] asks, without making their row: a user refused
  /// is no reason to know them, and the name may be one they picked for the occasion.
  pub async fn placement_letting_in(
    self: &Arc<Self>,
    client: &Client,
    username: &str,
    from: IpAddr,
    allowed: &[String],
  ) -> Placement {
    let placement = self.placed(username, Some(from), false);
    let options = self.config.current();
    let groups = &options.values.transfers.groups;
    if allowed.iter().any(|group| placement.is_in(group))
      || !allowed
        .iter()
        .filter_map(|name| groups.get(name))
        .any(groups::decided_by_server)
    {
      return placement;
    }
    self
      .asked_placement(client, username, Some(from), false, false)
      .await
  }

  /// [`Directory::fetch_placement`], with the country's groups those of the address `from` when
  /// given, making the user's row when it asks only with `makes_row`.
  async fn asked_placement(
    self: &Arc<Self>,
    client: &Client,
    username: &str,
    from: Option<IpAddr>,
    force: bool,
    makes_row: bool,
  ) -> Placement {
    let known = self
      .groups
      .facts(username)
      .is_some_and(|facts| facts.statistics.is_some() || facts.presence.is_some());
    if !known || force {
      self.groups.update(username, true, |_| {});
      let statistics = if makes_row {
        self.statistics_of(client, username).await
      } else {
        self.statistics_reported(client, username).await
      };
      if let Err(e) = statistics {
        warn!(username, error = %e, "statistics for the user's groups not fetched");
      }
      if let Err(e) = self.status_of(client, username).await {
        warn!(username, error = %e, "status for the user's groups not fetched");
      }
    }
    let placement = self.placed(username, from, false);
    trace!(
      username,
      queue = placement.queue,
      speed = placement.speed,
      "user's groups"
    );
    placement
  }

  /// Asks the server for `username`'s statistics now for ourselves, through the API or for
  /// their groups, keeps them and touches the user, which makes their row when there was none
  /// when asked. A user with a row then is only filled in, so forgetting them while the answer
  /// is on its way is not undone.
  pub async fn statistics_of(
    &self,
    client: &Client,
    username: &str,
  ) -> Result<StatisticsSnapshot, ClientError> {
    let known = self.known.has(username);
    let taken = self.statistics_reported(client, username).await?;
    if !known {
      self.touch(username, Touch::Asked).await;
    }
    Ok(taken)
  }

  /// Asks the server for `username`'s statistics again, keeps them and fills them into the
  /// user's row when there is one.
  async fn statistics_reported(
    &self,
    client: &Client,
    username: &str,
  ) -> Result<StatisticsSnapshot, ClientError> {
    let fetched = client.users().statistics(username).await?;
    Ok(self.statistics_fetched(username, &fetched.stats).await)
  }

  /// Asks the server for `username`'s statistics now and keeps them for the user's groups,
  /// leaving the user's row to the caller.
  pub(super) async fn statistics_untouched(
    &self,
    client: &Client,
    username: &str,
  ) -> Result<StatisticsSnapshot, ClientError> {
    let fetched = client.users().statistics(username).await?;
    Ok(self.statistics_kept(username, &fetched.stats))
  }

  /// Statistics the server gave: kept, and filled into the user's row when there is one.
  async fn statistics_fetched(&self, username: &str, stats: &UserStats) -> StatisticsSnapshot {
    let taken = self.statistics_kept(username, stats);
    let touch = Touch::Statistics(taken.statistics.clone());
    self.touch(username, touch).await;
    taken
  }

  /// Statistics we asked for, kept for the user's groups. Their summary is not pushed here: the
  /// touch with them, or the refresh that asked for them, writes the row, which pushes it.
  fn statistics_kept(&self, username: &str, stats: &UserStats) -> StatisticsSnapshot {
    let taken = snapshot(stats);
    self.learned(username, true, |facts| {
      facts.statistics = Some(taken.clone());
    });
    taken
  }

  /// Changes what the server said of `username` with `change`, making their entry when `create`
  /// or when it exists, and has the shares forget their browse views when it took a share from
  /// them. Says whether it moved the groups of a user with a row, whose cached summary is dropped
  /// then; pushing it is the caller's.
  fn learned(&self, username: &str, create: bool, change: impl FnOnce(&mut Facts)) -> bool {
    let options = self.config.current();
    let mut moved = None;
    self.groups.update(username, create, |facts| {
      let before = facts.clone();
      change(facts);
      moved = groups::moves(&options.values, &before, facts).then(|| (before, facts.clone()));
    });
    if let Some((before, after)) = &moved {
      if self.view_left(username, before, after) {
        self.shares.forget_browse_views();
      }
      self.groups_moved();
    }
    let shown = moved.is_some() && self.known.has(username);
    if shown {
      self.forget(username);
    }
    shown
  }

  /// Whether `username`'s facts going from `before` to `after` took them out of a view of the
  /// shares that is theirs for their groups. A user who comes into such a view leaves the one
  /// everyone has, which is still browsed with.
  fn view_left(&self, username: &str, before: &Facts, after: &Facts) -> bool {
    let saw = self.sees_by(username, before);
    !saw.is_empty() && saw != self.sees_by(username, after)
  }

  /// Keeps the address the server reported for `username`, when anything is known of them, and
  /// pushes the summary of a user with a row whom it moves to other countries' groups or shows in
  /// another country.
  pub(super) async fn address_reported(&self, username: &str, address: IpAddr) {
    let mut before = None;
    let known = self.groups.update(username, false, |facts| {
      before = facts.address.replace(address);
    });
    if !known || before == Some(address) || !self.known.has(username) {
      return;
    }
    let options = self.config.current();
    let grouped = |address| self.country_grouped_by(&options.values, address);
    let moved = grouped(before) != grouped(Some(address));
    if moved {
      self.groups_moved();
    }
    let shown = self.known.country(username).is_none()
      && before.and_then(|address| self.country_at(address)) != self.country_at(address);
    if moved || shown {
      self.forget(username);
      self.push(username).await;
    }
  }

  /// Asks the server for `username`'s status now and keeps it. The reply is also raised as a
  /// status change, which the client marks as asked for when this call took it.
  pub async fn status_of(
    &self,
    client: &Client,
    username: &str,
  ) -> Result<UserStatus, StatusUnread> {
    let (status, moved) = self.status_unpushed(client, username).await?;
    if moved {
      self.push(username).await;
    }
    Ok(status)
  }

  /// [`Directory::status_of`] leaving the push to the caller: says whether the status moved
  /// the groups of a user with a row whose summary is the caller's to push.
  pub(super) async fn status_unpushed(
    &self,
    client: &Client,
    username: &str,
  ) -> Result<(UserStatus, bool), StatusUnread> {
    let before = self.groups.facts(username).unwrap_or_default();
    let status = client.users().status(username).await?;
    let Some(presence) = UserPresence::known(status.presence) else {
      let presence = format!("{:?}", status.presence);
      debug!(
        username,
        presence, "user status with a presence the protocol does not name"
      );
      return Err(StatusUnread::Unnamed(format!(
        "the server gave {username} a presence the protocol does not name"
      )));
    };
    let moved = self.status_fetched(username, presence, status.is_privileged, &before);
    let status = UserStatus {
      presence,
      is_privileged: status.is_privileged,
    };
    Ok((status, moved))
  }

  /// The status we asked for of `username`, known as `before` when we asked, kept. The same
  /// reply is also raised as a status change, and either may be taken first, so both tell of a
  /// change missed while disconnected, and whether it moved the groups is worked out from
  /// `before`. Says whether it moved the groups of a user with a row whose summary is the
  /// caller's to push: a watched user's is pushed by the touch the reply's event makes.
  pub(super) fn status_fetched(
    &self,
    username: &str,
    presence: UserPresence,
    is_privileged: bool,
    before: &Facts,
  ) -> bool {
    self.tell_missed(username, presence);
    let watched = self.is_watched(username);
    self.learned(username, true, |facts| {
      facts.presence = Some(presence);
      facts.privileged = is_privileged;
    });
    let after = self.groups.facts(username).unwrap_or_default();
    let options = self.config.current();
    let moved = groups::moves(&options.values, before, &after) && self.known.has(username);
    moved && !watched
  }

  /// Tells of a buddy's move from the presence we knew when the last server session ended to
  /// `presence`, the first we hear in this one; says whether it was that first word. Only the
  /// first caller finds the presence we knew, so a change is told once.
  fn tell_missed(&self, username: &str, presence: UserPresence) -> bool {
    let Some(before) = lock(&self.groups.missed).remove(username) else {
      return false;
    };
    if before != presence {
      self.presence_moved(username, before, presence);
    }
    true
  }

  /// Asks the server to tell us when `username`'s status changes, and takes their statistics
  /// and status now. A user the server watches already in this session is left as is; a
  /// failure is logged and changes nothing else. The watch lasts the session.
  pub async fn watch(&self, client: &Client, username: &str) {
    if self.kept_watched(username) {
      return;
    }
    if let Err(e) = self.watch_once(client, username, false, Reason::Kept).await {
      warn!(username, error = %e, "user not watched");
    }
  }

  /// Watches `username` as [`Directory::watch`] does, and says how it went, for a caller that
  /// handles a failure itself.
  pub async fn try_watch(&self, client: &Client, username: &str) -> Result<(), ClientError> {
    if self.kept_watched(username) {
      return Ok(());
    }
    self.watch_once(client, username, false, Reason::Kept).await
  }

  /// Watches `username` as [`Directory::watch`] does, asking the server again even when it
  /// watches them already, and says how it went.
  pub async fn watch_again(&self, client: &Client, username: &str) -> Result<(), ClientError> {
    // kept for the session whether it watched them already or not
    self.kept_watched(username);
    self.watch_once(client, username, true, Reason::Kept).await
  }

  /// Watches `username` as [`Directory::watch`] does for an upload of theirs. A user watched
  /// for nothing else is unwatched by [`Directory::uploads_ended`] once the upload queue holds
  /// none of theirs.
  pub async fn watch_for_uploads(&self, client: &Client, username: &str) {
    if let Err(e) = self
      .watch_once(client, username, false, Reason::Uploads)
      .await
    {
      warn!(username, error = %e, "user not watched");
    }
  }

  /// Whether `username` is watched, kept watched for the session from here on when they are,
  /// decided with the watched users held, as [`Directory::uploads_ended`] unwatches with them
  /// held. A caller that watches a user only when they are not watched asks this, so a user
  /// watched for their uploads alone stays watched for it.
  pub fn kept_watched(&self, username: &str) -> bool {
    let watched = self.groups.watched();
    lock(&self.groups.for_uploads).remove(username);
    watched.contains(username)
  }

  /// The watch itself, one per user at a time: a caller that waited while another watched the
  /// user takes that watch for its own, and one that finds the user watched already is done
  /// unless `again`. A watch for a `reason` other than uploads keeps the user watched for the
  /// session.
  async fn watch_once(
    &self,
    client: &Client,
    username: &str,
    again: bool,
    reason: Reason,
  ) -> Result<(), ClientError> {
    let (mut turn, before) = self.groups.line_up(username);
    turn.take().await;
    if self.groups.watch_count(username) != before || (!again && self.is_watched(username)) {
      if reason == Reason::Kept {
        lock(&self.groups.for_uploads).remove(username);
      }
      return Ok(());
    }
    let asking = Asking::new(&self.groups, username);
    let watched = client.users().watch(username).await?;
    // the server watches them from its answer on, so the status asked for next, which the
    // follower of the client's events may take before this task does, finds them watched
    if !self.watch_taken(asking, reason) {
      debug!(
        username,
        "user forgotten while the watch was asked for; not watched"
      );
      self.unwatch_forgotten(username).await;
      return Ok(());
    }
    self.statistics_fetched(username, &watched.stats).await;
    if let Err(e) = self.status_of(client, username).await {
      warn!(username, error = %e, "status of a watched user not fetched");
    }
    turn.completed();
    debug!(username, "user watched");
    Ok(())
  }

  /// Stops the server's status reports of `username`, in their watch turn, so a watch of theirs
  /// on its way is answered first.
  pub async fn unwatch(&self, client: &Client, username: &str) -> Result<(), ClientError> {
    let (mut turn, _) = self.groups.line_up(username);
    turn.take().await;
    client.users().unwatch(username).await?;
    let mut watched = self.groups.watched();
    watched.remove(username);
    lock(&self.groups.for_uploads).remove(username);
    debug!(username, "user no longer watched");
    Ok(())
  }

  /// An upload task of `username` ended: a user watched for their uploads alone of whom the
  /// upload queue holds none is unwatched, so the cache may forget them. Decided in their watch
  /// turn, so an upload queued before it keeps the watch, and one whose task starts after it
  /// watches them again. A user someone else waits to watch stays watched, as that caller may
  /// take a watch completed before as its own.
  pub async fn uploads_ended(&self, client: &Client, username: &str) {
    let (mut turn, _) = self.groups.line_up(username);
    turn.take().await;
    if turn.waited_for() {
      return;
    }
    // read before any lock of the cache's, as the queue looks up groups here with its own held
    let queued = self
      .groups
      .facts
      .queued
      .get()
      .is_some_and(|users| users().iter().any(|user| user == username));
    if queued {
      return;
    }
    {
      let mut watched = self.groups.watched();
      if !lock(&self.groups.for_uploads).remove(username) {
        return;
      }
      watched.remove(username);
    }
    match client.users().unwatch(username).await {
      Ok(()) => debug!(username, "user watched for their uploads no longer watched"),
      Err(e) => debug!(
        username,
        error = %e,
        "the server was not told to stop watching a user whose uploads ended"
      ),
    }
  }

  /// Whether the server knows `username`: watching them is the one question it answers no to.
  /// Asked in their watch turn, so a watch of theirs on its way is answered first, and a user
  /// the server did not watch for us before is not watched afterwards.
  pub(super) async fn exists(&self, client: &Client, username: &str) -> bool {
    let (mut turn, _) = self.groups.line_up(username);
    turn.take().await;
    match client.users().watch(username).await {
      Err(e) if e.kind() == ErrorKind::UserNotFound => false,
      Err(e) => {
        debug!(username, error = %e, "whether the user exists not asked; taken as existing");
        true
      }
      Ok(_) => {
        if !self.is_watched(username)
          && let Err(e) = client.users().unwatch(username).await
        {
          debug!(username, error = %e, "user watched to ask whether they exist not unwatched");
        }
        true
      }
    }
  }

  /// Puts the user of the watch `asking`, answered now, among the watched users, unless they
  /// were forgotten since it was asked for; says whether they were. Decided with the watched
  /// users held, as [`Directory::forget_watched`] forgets with them held, so the two never
  /// cross.
  fn watch_taken(&self, asking: Asking<'_>, reason: Reason) -> bool {
    let mut watched = self.groups.watched();
    if asking.forgotten() {
      return false;
    }
    let mut for_uploads = lock(&self.groups.for_uploads);
    match reason {
      Reason::Uploads => for_uploads.insert(asking.username.clone()),
      Reason::Kept => for_uploads.remove(&asking.username),
    };
    watched.insert(asking.username.clone());
    true
  }

  /// Forgets `username` for the watched users: off them, without telling the server, and their
  /// watch on its way to the server, if any, marked forgotten, both with the watched users held.
  /// A status of theirs handled from here on makes no touch, and a watch asked for before does
  /// not watch them. Says what [`Directory::unforget_watched`] puts back.
  pub(super) fn forget_watched(&self, username: &str) -> Unwatched {
    let mut watched = self.groups.watched();
    let was = watched.remove(username);
    let mut asking = lock(&self.groups.asking);
    let marked = asking
      .get_mut(username)
      .is_some_and(|forgotten| std::mem::replace(forgotten, true));
    Unwatched { was, marked }
  }

  /// Undoes [`Directory::forget_watched`] when there was nobody to forget: `username` is
  /// watched again when they were, and their watch on its way is marked as it was.
  pub(super) fn unforget_watched(&self, username: &str, before: Unwatched) {
    let mut watched = self.groups.watched();
    if before.was {
      watched.insert(username.to_string());
    }
    if let Some(forgotten) = lock(&self.groups.asking).get_mut(username) {
      *forgotten = before.marked;
    }
  }

  /// Tells the server to stop watching `username`, who was forgotten and is off the watched
  /// users already.
  pub(super) async fn unwatch_forgotten(&self, username: &str) {
    let Some(client) = self.client.get() else {
      return;
    };
    match client.users().unwatch(username).await {
      Ok(()) => debug!(username, "forgotten user no longer watched"),
      Err(e) => debug!(
        username,
        error = %e,
        "the server was not told to stop watching a forgotten user; what it says is dropped"
      ),
    }
  }

  /// Asks the server for the watched `username`'s statistics again in the background, unless
  /// that is under way; the server pushes their presence and not what they share. The stop
  /// waits for it.
  pub fn refetch_statistics(self: &Arc<Self>, username: &str) {
    let Some(client) = self.client.get().cloned() else {
      return;
    };
    if !lock(&self.groups.refetching).insert(username.to_string()) {
      return;
    }
    let (this, username) = (self.clone(), username.to_string());
    self.tasks.spawn(
      async move {
        if let Err(e) = this.statistics_reported(&client, &username).await
          && let Some(suppressed) = REFETCH_FAILED.allow()
        {
          warn!(username, suppressed, error = %e, "statistics of a user not fetched again");
        }
        lock(&this.groups.refetching).remove(&username);
      }
      .in_current_span(),
    );
  }

  /// The server's list of privileged users, which it sends whole at login: every user on it is
  /// privileged from now on, and every other user the cache calls privileged is not. The
  /// summaries of the users with a row whose groups that moves are pushed in the background, as
  /// the list names thousands, and the client's events wait meanwhile. The stop waits for them.
  pub fn privileged_listed(self: &Arc<Self>, usernames: &[String]) {
    let listed: HashSet<&str> = usernames.iter().map(String::as_str).collect();
    let mut moved = self.privileges_ended(&listed);
    let unlisted = moved.len();
    moved.extend(
      usernames
        .iter()
        .filter(|username| self.learned(username, true, |facts| facts.privileged = true))
        .cloned(),
    );
    debug!(
      users = usernames.len(),
      unlisted,
      moved = moved.len(),
      "privileged users listed"
    );
    self.push_in_background(moved);
  }

  /// The server says `username` was granted privileges: they are privileged from now on, and
  /// their summary is pushed in the background when that moves their groups.
  pub fn privileges_granted(self: &Arc<Self>, username: &str) {
    if self.learned(username, true, |facts| facts.privileged = true) {
      self.push_in_background(vec![username.to_string()]);
    }
  }

  /// Takes the privileges away from every user the cache calls privileged whom `listed` does
  /// not name, in one write so a status taken meanwhile is not undone, and has the shares forget
  /// their browse views when it took a share from any; returns those with a row whose groups that
  /// moved, whose cached summaries are dropped.
  fn privileges_ended(&self, listed: &HashSet<&str>) -> Vec<String> {
    let options = self.config.current();
    let moved: Vec<(String, Facts, Facts)> = {
      let mut entries = self.groups.facts.write();
      entries
        .by_user
        .iter_mut()
        .filter(|(username, entry)| entry.facts.privileged && !listed.contains(username.as_str()))
        .filter_map(|(username, entry)| {
          let before = entry.facts.clone();
          entry.facts.privileged = false;
          groups::moves(&options.values, &before, &entry.facts)
            .then(|| (username.clone(), before, entry.facts.clone()))
        })
        .collect()
    };
    if moved
      .iter()
      .any(|(username, before, after)| self.view_left(username, before, after))
    {
      self.shares.forget_browse_views();
    }
    if !moved.is_empty() {
      self.groups_moved();
    }
    let moved: Vec<String> = moved
      .into_iter()
      .map(|(username, ..)| username)
      .filter(|username| self.known.has(username))
      .collect();
    for username in &moved {
      self.forget(username);
    }
    moved
  }

  /// Pushes the summaries of `usernames` in a task of their own. The stop waits for it.
  fn push_in_background(self: &Arc<Self>, usernames: Vec<String>) {
    if usernames.is_empty() {
      return;
    }
    let this = self.clone();
    self.tasks.spawn(
      async move {
        for username in &usernames {
          this.push(username).await;
        }
      }
      .in_current_span(),
    );
  }

  /// A status the server sent of `username`: kept when we know them, and their summary pushed
  /// when it moves their groups, unless the server watches them, as the touch of their row with
  /// it pushes that one, or we `asked` for it, as the request that did pushes it. Says whether
  /// it watches them, and the presence known before in this session, or none for the first word
  /// on a buddy after a reconnect, whose change while we were not connected is told of here
  /// unless our own request's reply was taken first.
  pub async fn status_received(
    &self,
    username: &str,
    presence: UserPresence,
    is_privileged: bool,
    asked: bool,
  ) -> StatusReceived {
    let first = self.tell_missed(username, presence);
    let watched = self.is_watched(username);
    let mut previous = None;
    let moved = self.learned(username, false, |facts| {
      previous = facts.presence.replace(presence);
      facts.privileged = is_privileged;
    });
    if moved && !watched && !asked {
      self.push(username).await;
    }
    if first {
      previous = None;
    }
    StatusReceived {
      watched,
      previous,
      moved: watched && (moved || (asked && self.known.has(username))),
    }
  }

  /// Touches the watched `username`'s row with the status `received` came from, which pushes
  /// their summary. A touch dropped because the writer is behind pushes nothing, so the summary
  /// of a user whose groups the status moved, or may have moved, is pushed here then.
  pub async fn touch_watched(&self, username: &str, received: &StatusReceived, touch: Touch) {
    if !self.toucher.send(username, touch).await && received.moved {
      debug!(
        username,
        "status touch dropped; the summary it moved pushed at once"
      );
      self.push(username).await;
    }
  }

  /// Statistics the server sent of `username`: kept when we know them, and their summary pushed
  /// when they move their groups, unless we `asked` for them: the request that did writes them
  /// to the row, which pushes it. Either may be taken first.
  pub async fn statistics_received(&self, username: &str, stats: &UserStats, asked: bool) {
    let moved = self.learned(username, false, |facts| {
      facts.statistics = Some(snapshot(stats));
    });
    if moved && !asked {
      self.push(username).await;
    }
  }

  /// Whether the server watches `username` for us in this session.
  pub fn is_watched(&self, username: &str) -> bool {
    self.groups.watched().contains(username)
  }

  /// The users the server watches for us, by name.
  pub fn watched_users(&self) -> Vec<String> {
    let mut users: Vec<String> = self.groups.watched().iter().cloned().collect();
    users.sort();
    users
  }

  /// Every user the cache knows, by name, with what the server last said of them.
  pub fn cached_users(&self) -> Vec<CachedUser> {
    let entries = self.groups.facts.read();
    let mut users: Vec<CachedUser> = entries
      .by_user
      .iter()
      .map(|(username, Entry { facts, .. })| CachedUser {
        username: username.clone(),
        statistics: facts.statistics.clone(),
        status: facts.presence.map(|presence| UserStatus {
          presence,
          is_privileged: facts.privileged,
        }),
      })
      .collect();
    users.sort_by(|a, b| a.username.cmp(&b.username));
    users
  }

  /// The server session ended, and with it the server's watching of every user. The presence
  /// of each buddy is kept as what we last knew, against which the next session's first word
  /// on them is told of.
  pub fn session_ended(&self) {
    self.stop_reading_presence();
    {
      let mut watched = self.groups.watched();
      watched.clear();
      lock(&self.groups.for_uploads).clear();
    }
    let known: HashMap<String, UserPresence> = self
      .buddy_names()
      .into_iter()
      .filter_map(|username| {
        let presence = self.groups.facts(&username)?.presence?;
        Some((username, presence))
      })
      .collect();
    *lock(&self.groups.missed) = known;
  }

  /// Client events were lost while logged in, and a status the server sent of a watched user
  /// among them is gone, as it sends the next only when that changes: each watched user's
  /// status is asked for again in the background, one after another, and the reply's event
  /// takes it as any status. A watched buddy's move is told against the presence known now. A
  /// loss after this one starts the asks over; the next connect and the stop end them.
  pub fn read_presence_again(self: &Arc<Self>) {
    let Some(client) = self.client.get().cloned() else {
      return;
    };
    let reading = {
      let mut reading = lock(&self.groups.presence_again);
      reading.cancel();
      *reading = CancellationToken::new();
      reading.clone()
    };
    let watched = self.watched_users();
    let known: Vec<(String, UserPresence)> = watched
      .iter()
      .filter(|username| self.buddy(username).is_some())
      .filter_map(|username| {
        let presence = self.groups.facts(username)?.presence?;
        Some((username.clone(), presence))
      })
      .collect();
    {
      let mut missed = lock(&self.groups.missed);
      for (username, presence) in known {
        // a buddy not heard from since the session began keeps the presence it ended with
        missed.entry(username).or_insert(presence);
      }
    }
    debug!(
      users = watched.len(),
      "client events lost; the watched users' status asked again"
    );
    let this = self.clone();
    self.tasks.spawn(
      async move {
        for username in watched {
          if reading.is_cancelled() || !client.state().is_logged_in() {
            return debug!("the watched users' status no longer asked again");
          }
          if !this.is_watched(&username) {
            continue;
          }
          if let Err(e) = this.status_of(&client, &username).await {
            debug!(username, error = %e, "status of a watched user not asked again");
          }
        }
      }
      .in_current_span(),
    );
  }

  /// Stops the asks [`Directory::read_presence_again`] started.
  pub(super) fn stop_reading_presence(&self) {
    lock(&self.groups.presence_again).cancel();
  }

  /// Makes `change` to the groups or buddy standing of `usernames`, ticks
  /// [`Directory::blocks_moved`], then has the shares forget their browse views when it changed
  /// which shares any of them sees, so the view they had is not rewritten with the shares for no
  /// one.
  pub(super) fn regroup<'a>(
    &self,
    usernames: impl IntoIterator<Item = &'a str> + Clone,
    change: impl FnOnce(),
  ) {
    let before: Vec<_> = usernames
      .clone()
      .into_iter()
      .map(|u| self.sees(u))
      .collect();
    change();
    self.groups_moved();
    let after = usernames.into_iter().map(|u| self.sees(u));
    if after.ne(before) {
      self.shares.forget_browse_views();
    }
  }

  /// `username` left the group `from`, for the group `to` when given.
  pub(super) fn membership_moved(&self, username: &str, from: &str, to: Option<&str>) {
    self.groups.update(username, false, |facts| {
      facts.memberships.retain(|group| group != from);
      if let Some(to) = to
        && !facts.memberships.iter().any(|group| group == to)
      {
        facts.memberships.push(to.to_string());
        facts.memberships.sort();
      }
    });
  }

  /// `username` is in the groups `memberships` from now on.
  pub(super) fn memberships_changed(&self, username: &str, memberships: Vec<String>) {
    let create = !memberships.is_empty();
    self.groups.update(username, create, |facts| {
      facts.memberships = memberships;
    });
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  /// How many watches each task of the stress test makes, twice what catches a count read
  /// before lining up in every run on four cores.
  const ROUNDS: u64 = 20_000;

  /// Polls `watch` up to `polls` times, yielding between, and gives it up if it is not done
  /// by then; with `polls` 0, waits until it is done.
  async fn polled<F: Future>(watch: F, polls: u64) -> Option<F::Output> {
    if polls == 0 {
      // polled only when woken, so the tasks waiting leave the cores to the one holding the turn
      return Some(watch.await);
    }
    let mut watch = std::pin::pin!(watch);
    for _ in 0..polls {
      let poll = std::future::poll_fn(|cx| std::task::Poll::Ready(watch.as_mut().poll(cx)));
      if let std::task::Poll::Ready(done) = poll.await {
        return Some(done);
      }
      tokio::task::yield_now().await;
    }
    None
  }

  // threads and tasks racing for two users' watch turns, some given up at a random poll, each
  // doing what a watch does: in line, the count read, the turn, then the count read again, and
  // asking unless it changed. The count never goes down under one in line, and once every watch
  // is over nothing is left of them
  #[test]
  fn watch_turns_at_once_drop_no_count_and_leave_nothing() {
    const USERS: [&str; 2] = ["alice", "bob"];
    let runtime = tokio::runtime::Builder::new_multi_thread()
      .worker_threads(4)
      .enable_all()
      .build()
      .unwrap();
    let groups = Arc::new(GroupCache::default());
    let dropped = Arc::new(AtomicU64::new(0));
    runtime.block_on(async {
      let tasks: Vec<_> = (0..8u64)
        .map(|task| {
          let (groups, dropped) = (groups.clone(), dropped.clone());
          tokio::spawn(async move {
            // xorshift, seeded per task
            let mut seed = task * 2_654_435_761 + 1;
            let mut next = move |below: u64| {
              seed ^= seed << 13;
              seed ^= seed >> 7;
              seed ^= seed << 17;
              seed % below
            };
            for _ in 0..ROUNDS {
              let user = USERS[next(2) as usize];
              let asking = next(3);
              // one in four is given up at a random poll
              let polls = if next(4) == 0 { 1 + next(4) } else { 0 };
              let (groups, dropped) = (&groups, &dropped);
              let watch = async move {
                let (mut turn, before) = groups.line_up(user);
                turn.take().await;
                let after = groups.watch_count(user);
                if after < before {
                  dropped.fetch_add(1, Ordering::SeqCst);
                }
                if after == before {
                  for _ in 0..asking {
                    tokio::task::yield_now().await;
                  }
                  turn.completed();
                }
              };
              polled(watch, polls).await;
            }
          })
        })
        .collect();
      for task in tasks {
        task.await.unwrap();
      }
    });
    let dropped = dropped.load(Ordering::SeqCst);
    let left = lock(&groups.watches).clone();
    let held: Vec<&str> = USERS
      .into_iter()
      .filter(|u| groups.watching.held(u))
      .collect();
    assert_eq!(
      (dropped, left, held),
      (0, HashMap::new(), Vec::new()),
      "counts dropped under one in line, counts and turns left"
    );
  }

  #[test]
  fn fresh_names_keep_the_cache_bounded_and_the_users_it_must_keep() {
    let reported = Reported::default();
    lock(&reported.watched).insert("watched".to_string());
    reported.update("watched", true, |_| {});
    reported.update("privileged", true, |facts| facts.privileged = true);
    reported.update("member", true, |facts| {
      facts.memberships.push("friends".to_string());
    });
    reported.update("alice", true, |_| {});
    let fresh = |n: usize| format!("fresh{n}");
    let known = |reported: &Reported| reported.read().by_user.len();
    // up to the bound nothing is forgotten, and alice is read last
    let mut next = 0;
    while known(&reported) < KEPT {
      reported.update(&fresh(next), true, |_| {});
      next += 1;
    }
    assert!(reported.of("alice").is_some());
    reported.update(&fresh(next), true, |_| {});
    assert!(
      reported.of("alice").is_some(),
      "read after every fresh name but one"
    );
    assert!(
      reported.of(&fresh(0)).is_none(),
      "the one used longest ago goes first"
    );

    for n in next + 1..next + 5 * KEPT {
      reported.update(&fresh(n), true, |_| {});
    }
    let kept = known(&reported);
    assert!(kept <= KEPT + KEPT / 10 + 3, "{kept} users kept");
    for name in ["watched", "privileged", "member"] {
      assert!(reported.of(name).is_some(), "{name} was forgotten");
    }
    assert!(reported.of(&fresh(next + 5 * KEPT - 1)).is_some());
  }
}
