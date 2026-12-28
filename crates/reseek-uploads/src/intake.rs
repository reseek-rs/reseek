//! Deciding a peer's request to queue an upload from us, once the network's edge passed it.
//! Requests are decided one at a time per user and [`DECIDING`] at a time over every user; a
//! request waits for its user's turn before it takes one of those, so one user cannot hold them
//! all. When the requests waiting would take more than [`BACKLOG_MILLIS`] at the pace of the
//! last ones decided, a new request is dropped, since its peer would have given up by then, and
//! so is one finding [`WAITING`] waiting, whatever the pace.
//! A request of a user not in the queue is refused when the queue holds [`QUEUED_USERS`]
//! users, or [`QUEUED_PER_ADDRESS`] from the request's address, counting those being decided.
//! A request for a file not shared to the request, or shared and gone from disk, is refused.
//! So is one whose user's queue has no slots, which also ends the uploads still waiting there,
//! unless the user is privileged. One for a file it sees that is queued to its user already is
//! answered as queued, and one past the limits of its user's group is refused, unless the user is
//! privileged. A request for a file of a relay agent that cannot say now whether it has it, being
//! away, loading its shares or slow to answer, is failed instead, so the peer asks again.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use api_types::transfers::{EnqueueFailure, SendFilesResponse};
use chrono::Utc;
use reseek_shares::LogLimiter;
use reseek_shares::lock;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, SemaphorePermit};
use tracing::{Instrument, debug, info, trace, warn};

use super::enqueue::Enqueued;
use super::{Uploads, limits};
use reseek_config::NOT_SHARED;
use reseek_shares::{LOCAL_HOST, Resolved};
use reseek_telemetry::millis;
use reseek_users::Placement;

/// What a peer is told when too many requests wait to be decided.
pub const OVERWHELMED: &str = "Overwhelmed with requests; try again later.";

/// What a peer is told when the queue takes no new user now. Clients show a reason they do not
/// know as the request's end and do not ask again on their own.
pub const QUEUE_FULL: &str = "Queue full";

/// What a peer is told when deciding its request failed here.
pub const ENQUEUE_FAILED: &str = "Enqueue failed due to internal error";

/// Why an upload is not queued.
#[derive(Debug)]
pub enum NotQueued {
  /// refused, with the reason the peer is told as written
  Refused(String),
  /// refused for a daily or weekly limit, with our words for it and the groups that decided it,
  /// which may be told a reason of their own
  Limited {
    /// the limit reached, in the words other clients know
    reason: &'static str,
    /// the groups of the request
    placement: Box<Placement>,
  },
  /// refused for a queue with no upload slots, with the groups that decided it, which may be told
  /// a reason of their own
  NoSlots(Box<Placement>),
  /// the file cannot be queued now; the peer is told the upload failed, so it asks again
  Later,
  /// something here failed, as said
  Failed(String),
}

impl From<String> for NotQueued {
  fn from(error: String) -> Self {
    Self::Failed(error)
  }
}

impl std::fmt::Display for NotQueued {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    match self {
      Self::Refused(reason) => f.write_str(reason),
      Self::Limited { reason, .. } => f.write_str(reason),
      Self::NoSlots(placement) => {
        write!(f, "the group {} has no upload slots", placement.queue)
      }
      Self::Later => f.write_str("the file cannot be queued now"),
      Self::Failed(error) => f.write_str(error),
    }
  }
}

/// How many users may have uploads in the queue at once. A new user past them is refused until
/// one leaves, which bounds the queue over every user, and with it the users cache, which keeps
/// every user the queue holds.
pub const QUEUED_USERS: usize = 10_000;

/// How many of the users in the queue may have asked from one address. A peer names itself as it
/// likes, so without it one host could hold every place under names it makes up. IPv6 addresses
/// count by their /64, which one host often holds whole.
pub const QUEUED_PER_ADDRESS: usize = 100;

/// The address `ip` counts against in [`QUEUED_PER_ADDRESS`]: an IPv4 address, mapped or not,
/// as itself, and an IPv6 address as its first 64 bits.
fn counted_as(ip: IpAddr) -> IpAddr {
  match ip.to_canonical() {
    IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
    v4 => v4,
  }
}

/// The longest the requests waiting may take, at the pace of the last ones, in milliseconds.
const BACKLOG_MILLIS: f64 = 180_000.0;

/// The most requests that may wait to be decided, whatever their pace; each holds a task.
const WAITING: usize = 10_000;

/// How many requests are decided at once over every user.
const DECIDING: usize = 10;

/// Requests dropped for too many waiting, which come in bursts.
static DROPPED: LogLimiter = LogLimiter::new();
/// Requests refused, which a peer can repeat at any rate.
static REFUSED: LogLimiter = LogLimiter::new();
/// Requests refused for a queue that takes no new user, which one host can repeat at any rate.
static FULL: LogLimiter = LogLimiter::new();
/// Shared files missing or changed on disk, which every request for them finds again.
static DRIFTED: LogLimiter = LogLimiter::new();

/// The turns requests take and how long the last ones took.
pub(super) struct Intake {
  /// one request per user at a time; a turn is made when a request first needs it
  turns: Mutex<HashMap<String, Arc<Semaphore>>>,
  /// the requests decided at once over every user
  deciding: Semaphore,
  /// requests waiting for either
  pub(super) waiting: AtomicUsize,
  /// the addresses users count against in the queue's bounds
  addresses: Mutex<Addresses>,
  /// the moving average of the time decided requests held their turn, in milliseconds, as `f64`
  /// bits; 0 before the first
  pub(super) latency: AtomicU64,
}

impl Default for Intake {
  fn default() -> Self {
    Self {
      turns: Mutex::new(HashMap::new()),
      deciding: Semaphore::new(DECIDING),
      waiting: AtomicUsize::new(0),
      addresses: Mutex::new(Addresses::default()),
      latency: AtomicU64::new(0f64.to_bits()),
    }
  }
}

/// The addresses users asked from, which the queue's bounds count.
#[derive(Default)]
struct Addresses {
  /// of each user whose request was queued, kept while the queue holds them
  queued: HashMap<String, IpAddr>,
  /// of each user whose request is being decided; one each, as a user's requests are decided
  /// one at a time
  deciding: HashMap<String, IpAddr>,
}

/// A user's place in the queue's bounds while their request is decided, given up when dropped.
struct Deciding<'a> {
  addresses: &'a Mutex<Addresses>,
  username: String,
}

impl Drop for Deciding<'_> {
  fn drop(&mut self) {
    lock(self.addresses).deciding.remove(&self.username);
  }
}

/// A request's turn: its user's, then one of the deciding turns.
struct Turn<'a> {
  _user: OwnedSemaphorePermit,
  _deciding: SemaphorePermit<'a>,
}

/// Counts a request as waiting while it lives, so one given up still leaves the count.
struct Waiting<'a>(&'a AtomicUsize);

impl Drop for Waiting<'_> {
  fn drop(&mut self) {
    self.0.fetch_sub(1, Ordering::AcqRel);
  }
}

impl Intake {
  /// Waits for `username`'s turn, then for one of the deciding turns; returns the turn and how
  /// many requests still wait.
  async fn turn(&self, username: &str) -> (Turn<'_>, usize) {
    self.waiting.fetch_add(1, Ordering::AcqRel);
    let waiting = Waiting(&self.waiting);
    // taken under the lock, so the collection never drops a turn a request is about to wait on
    let user = lock(&self.turns)
      .entry(username.to_string())
      .or_insert_with(|| Arc::new(Semaphore::new(1)))
      .clone();
    let user = user
      .acquire_owned()
      .await
      .expect("a user's turn is never closed");
    let deciding = self
      .deciding
      .acquire()
      .await
      .expect("the deciding turns are never closed");
    drop(waiting);
    let left = self.waiting.load(Ordering::Acquire);
    (
      Turn {
        _user: user,
        _deciding: deciding,
      },
      left,
    )
  }

  /// The requests waiting and how long, in milliseconds, they would take at the pace of the
  /// last ones, when there are [`WAITING`] or more of them or they would take more than
  /// [`BACKLOG_MILLIS`].
  fn overwhelmed(&self) -> Option<(usize, f64)> {
    let latency = f64::from_bits(self.latency.load(Ordering::Acquire));
    let waiting = self.waiting.load(Ordering::Acquire);
    let backlog = waiting as f64 * latency;
    (waiting >= WAITING || backlog > BACKLOG_MILLIS).then_some((waiting, backlog))
  }

  /// Moves the pace toward `millis`, the time a request held its turn, with a weight of one
  /// half; the first request sets it.
  fn paced(&self, millis: f64) {
    self
      .latency
      .update(Ordering::AcqRel, Ordering::Acquire, |bits| {
        let pace = f64::from_bits(bits);
        let next = if pace == 0.0 {
          millis
        } else {
          (pace + millis) / 2.0
        };
        next.to_bits()
      });
  }

  /// Drops the turns of users nobody holds or waits for; skipped when a request is taking a
  /// turn right now.
  pub(super) fn collect_idle(&self) {
    let Ok(mut turns) = self.turns.try_lock() else {
      return debug!("user enqueue turns in use; collected at the next minute");
    };
    let before = turns.len();
    // a request holds a clone from before it waits until it is decided, so a turn only the
    // map refers to is neither held nor waited for
    turns.retain(|_, turn| Arc::strong_count(turn) > 1);
    let dropped = before - turns.len();
    if dropped > 0 {
      debug!(dropped, "idle user enqueue turns dropped");
    }
  }
}

/// Why a request is not queued.
pub(super) enum Refusal {
  /// the peer is told this
  Peer(&'static str),
  /// a daily or weekly limit of the request's groups is reached, as said
  Limit(&'static str, Box<Placement>),
  /// the queue the request's groups put it in has no slots
  NoSlots(Box<Placement>),
  /// the file is a relay agent's that is away; the peer is told to ask again later
  Later,
  /// something here failed, as said; the peer is told only that
  Failed(String),
}

impl From<Refusal> for NotQueued {
  fn from(refusal: Refusal) -> Self {
    match refusal {
      Refusal::Peer(reason) => Self::Refused(reason.to_string()),
      Refusal::Limit(reason, placement) => Self::Limited { reason, placement },
      Refusal::NoSlots(placement) => Self::NoSlots(placement),
      Refusal::Later => Self::Later,
      Refusal::Failed(error) => Self::Failed(error),
    }
  }
}

/// What a decision allows.
enum Decided {
  /// an upload of the file to the user is queued or running already, and stands for it
  Already,
  /// queuing the file found
  Accepted(Located),
}

/// Where a requested file stands.
pub(super) enum Locating {
  /// shared and on disk
  Found(Located),
  /// not shared, or gone from disk
  NotShared,
  /// a relay agent's that cannot say now whether it has it: away, loading its shares, or too
  /// slow to answer
  Later,
}

/// A shared file found on disk.
#[derive(Clone, Debug)]
pub(super) struct Located {
  /// where the share index has it
  pub resolved: Resolved,
  /// its size on disk now
  pub size: u64,
}

impl Uploads {
  /// Counts a request a peer sent to queue an upload.
  pub fn request_received(&self) {
    self.telemetry.metrics().enqueue.requests_received.inc();
  }

  /// Counts a request the network's edge refused.
  pub fn request_refused(&self) {
    self.telemetry.metrics().enqueue.requests_rejected.inc();
  }

  /// Whether too many requests wait to be decided: `WAITING`, or more than would be decided
  /// in `BACKLOG_MILLIS` at the pace of the last ones. A request that finds them so is counted
  /// as dropped and refused.
  pub fn overwhelmed(&self, username: &str) -> bool {
    let Some((waiting, backlog)) = self.intake.overwhelmed() else {
      return false;
    };
    let enqueue = &self.telemetry.metrics().enqueue;
    enqueue.requests_dropped.inc();
    enqueue.requests_rejected.inc();
    if let Some(suppressed) = DROPPED.allow() {
      warn!(
        username,
        waiting,
        backlog_ms = backlog as u64,
        suppressed,
        "upload request dropped; too many wait to be decided"
      );
    }
    true
  }

  /// Whether the queue takes no upload of `username`, asking from `from`, now, by
  /// `Uploads::full`; a refusal is counted. The decision of the request checks again and
  /// holds the user's place, so this only turns a request away early.
  pub fn queue_full(&self, username: &str, from: IpAddr) -> bool {
    let full = self.full(&mut lock(&self.intake.addresses), username, from);
    if let Some((users, from_there)) = full {
      self.refused_full(username, from, users, from_there);
    }
    full.is_some()
  }

  /// Holds the place of `username`, asking from `from`, in the queue's bounds while their
  /// request is decided; `None`, counted as a refusal, when the queue takes no upload of theirs
  /// by [`Uploads::full`]. Checked and held under one lock, so requests decided at once cannot
  /// all pass on the same free places.
  fn hold_place(&self, username: &str, from: IpAddr) -> Option<Deciding<'_>> {
    let full = {
      let mut addresses = lock(&self.intake.addresses);
      let full = self.full(&mut addresses, username, from);
      if full.is_none() {
        addresses.deciding.insert(username.to_string(), from);
      }
      full
    };
    if let Some((users, from_there)) = full {
      self.refused_full(username, from, users, from_there);
      return None;
    }
    Some(Deciding {
      addresses: &self.intake.addresses,
      username: username.to_string(),
    })
  }

  /// The users counted and those from `from`, when the queue takes no upload of `username`,
  /// asking from `from`: they have none in it, and it holds [`QUEUED_USERS`] users already, or
  /// [`QUEUED_PER_ADDRESS`] who asked from that address, counting the users whose requests are
  /// being decided.
  fn full(
    &self,
    addresses: &mut Addresses,
    username: &str,
    from: IpAddr,
  ) -> Option<(usize, usize)> {
    let queued: HashSet<String> = self.queue.users().into_iter().collect();
    if queued.contains(username) {
      return None;
    }
    addresses.queued.retain(|user, _| queued.contains(user));
    // a user both queued and being decided counts once, at the address they ask from now
    let mut counted: HashMap<&str, IpAddr> = addresses
      .queued
      .iter()
      .map(|(user, &ip)| (user.as_str(), ip))
      .collect();
    counted.extend(
      addresses
        .deciding
        .iter()
        .filter(|(user, _)| user.as_str() != username)
        .map(|(user, &ip)| (user.as_str(), ip)),
    );
    let users = queued.len()
      + counted
        .keys()
        .filter(|&&user| !queued.contains(user))
        .count();
    let from = counted_as(from);
    let from_there = counted
      .values()
      .filter(|&&ip| counted_as(ip) == from)
      .count();
    (users >= QUEUED_USERS || from_there >= QUEUED_PER_ADDRESS).then_some((users, from_there))
  }

  /// Counts and logs a request of `username` from `from` refused for a full queue.
  fn refused_full(&self, username: &str, from: IpAddr, users: usize, from_there: usize) {
    self.telemetry.metrics().enqueue.requests_rejected.inc();
    if let Some(suppressed) = FULL.allow() {
      warn!(
        username,
        %from,
        users,
        from_there,
        suppressed,
        "upload request refused; the queue takes no new user now"
      );
    }
  }

  /// The request of `username`, asking from `from`, was queued: they count against that address
  /// while the queue holds them.
  pub(super) fn queued_from(&self, username: &str, from: IpAddr) {
    lock(&self.intake.addresses)
      .queued
      .insert(username.to_string(), from);
  }

  /// Decides the request of `username` from `from`, who sees the shares of the groups `sees`,
  /// for `filename`, which passed the network's edge, and queues the upload when it is accepted.
  /// A refusal carries the reason the peer is told. One for a daily or weekly limit or a queue with
  /// no slots carries the groups that decided it, so the caller can tell the reason those groups
  /// set.
  pub async fn request(
    &self,
    username: &str,
    from: IpAddr,
    filename: &str,
    sees: BTreeSet<String>,
  ) -> Result<(), NotQueued> {
    // decided on a task of its own that holds the user's turn to the end, so a caller that
    // stops waiting leaves no upload half queued and the user's next request waits for this one
    let this = self.this();
    let (username, filename) = (username.to_owned(), filename.to_owned());
    let ran = self.tasks.spawn(
      async move { this.decide_request(&username, from, &filename, &sees).await }.in_current_span(),
    );
    match ran.await {
      Ok(result) => result,
      Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
      Err(e) => Err(NotQueued::Failed(format!(
        "the upload request was not decided: {e}"
      ))),
    }
  }

  /// The request of [`Uploads::request`], on the task it runs on.
  async fn decide_request(
    &self,
    username: &str,
    from: IpAddr,
    filename: &str,
    sees: &BTreeSet<String>,
  ) -> Result<(), NotQueued> {
    let (_turn, waiting) = self.intake.turn(username).await;
    self
      .telemetry
      .metrics()
      .enqueue
      .queue_depth
      .set(waiting as f64);
    let held = Instant::now();
    let decided = self.decide_in_turn(username, from, filename, sees).await;
    // every request decided sets the pace, a refused one too, since each held a turn
    self.intake.paced(millis(held));
    decided
  }

  /// The request of [`Uploads::decide_request`], under its user's turn.
  async fn decide_in_turn(
    &self,
    username: &str,
    from: IpAddr,
    filename: &str,
    sees: &BTreeSet<String>,
  ) -> Result<(), NotQueued> {
    let enqueue = &self.telemetry.metrics().enqueue;
    let Some(_place) = self.hold_place(username, from) else {
      return Err(NotQueued::Refused(QUEUE_FULL.to_string()));
    };
    let started = Instant::now();
    let decision = self.decide(username, Some(from), filename, sees).await;
    let decided = millis(started);
    enqueue.decision_latency.observe(decided);
    enqueue.decision_latency_current.update(decided);
    let located = match decision {
      Ok(Decided::Accepted(located)) => located,
      Ok(Decided::Already) => {
        enqueue.requests_accepted.inc();
        debug!(
          username,
          filename, "upload request for a file already queued"
        );
        return Ok(());
      }
      Err(refusal @ (Refusal::Peer(reason) | Refusal::Limit(reason, _))) => {
        enqueue.requests_rejected.inc();
        if let Some(suppressed) = REFUSED.allow() {
          debug!(
            username,
            filename, reason, suppressed, "upload request refused"
          );
        }
        return Err(refusal.into());
      }
      Err(Refusal::NoSlots(placement)) => {
        enqueue.requests_rejected.inc();
        if let Some(suppressed) = REFUSED.allow() {
          debug!(
            username,
            filename,
            group = placement.queue,
            suppressed,
            "upload request refused; the group has no upload slots"
          );
        }
        return Err(NotQueued::NoSlots(placement));
      }
      Err(Refusal::Later) => {
        enqueue.requests_rejected.inc();
        if let Some(suppressed) = REFUSED.allow() {
          debug!(
            username,
            filename, suppressed, "upload request failed; the agent holding the file is away"
          );
        }
        return Err(NotQueued::Later);
      }
      Err(Refusal::Failed(error)) => return Err(NotQueued::Failed(error)),
    };
    self.enqueue(username, filename, located, true).await?;
    self.queued_from(username, from);
    let total = millis(started);
    enqueue.latency.observe(total);
    enqueue.latency_current.update(total);
    enqueue.requests_accepted.inc();
    info!(
      username,
      filename,
      ms = total as u64,
      decision_ms = decided as u64,
      "upload request accepted"
    );
    Ok(())
  }

  /// Queues `files` to be offered to `username`, who did not ask for them, each decided as a
  /// request of theirs would be, with the shares they see as a buddy when they are one; a file
  /// queued or being sent to them already is answered as such and left as it is. These are our
  /// own sends, so the figures of the requests peers send are left alone.
  pub async fn send(&self, username: &str, files: Vec<String>) -> SendFilesResponse {
    // sent on a task of its own that holds the user's turn to the end, so a caller that stops
    // waiting leaves no file half queued and no file of the list left out
    let this = self.this();
    let username = username.to_owned();
    // kept to name the files as not sent when the runtime shuts down under the send
    let asked = files.clone();
    let ran = self
      .tasks
      .spawn(async move { this.send_each(&username, files).await }.in_current_span());
    match ran.await {
      Ok(sent) => sent,
      Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
      Err(e) => SendFilesResponse {
        queued: Vec::new(),
        already_sending: Vec::new(),
        failed: asked
          .into_iter()
          .map(|filename| EnqueueFailure {
            filename,
            message: format!("the file was not queued: {e}"),
          })
          .collect(),
      },
    }
  }

  /// The send of [`Uploads::send`], on the task it runs on.
  async fn send_each(&self, username: &str, files: Vec<String>) -> SendFilesResponse {
    let (sees, _) = self.users.search_sees(username, None).await;
    let mut sent = SendFilesResponse {
      queued: Vec::new(),
      already_sending: Vec::new(),
      failed: Vec::new(),
    };
    let (_turn, _) = self.intake.turn(username).await;
    for filename in files {
      match self.send_one(username, &filename, &sees).await {
        Ok(Enqueued::Queued) => {
          info!(username, filename, "file queued to be sent");
          sent.queued.push(filename);
        }
        Ok(Enqueued::Already) => {
          info!(username, filename, "file sent again is already being sent");
          sent.already_sending.push(filename);
        }
        Err(e) => {
          debug!(username, filename, error = %e, "file not sent");
          sent.failed.push(EnqueueFailure {
            filename,
            message: e.to_string(),
          });
        }
      }
    }
    sent
  }

  /// Sends `filename` to `username`, who sees the shares of `sees`, under their turn.
  async fn send_one(
    &self,
    username: &str,
    filename: &str,
    sees: &BTreeSet<String>,
  ) -> Result<Enqueued, NotQueued> {
    match self.decide(username, None, filename, sees).await {
      Ok(Decided::Already) => Ok(Enqueued::Already),
      Ok(Decided::Accepted(located)) => {
        self.enqueue(username, filename, located, false).await?;
        Ok(Enqueued::Queued)
      }
      Err(refusal) => Err(refusal.into()),
    }
  }

  /// Whether `username` may have `filename`: shared with them, on disk, and, unless they are
  /// privileged, waiting in a queue with slots and within the limits of their group. One refused
  /// for a queue with no slots ends the user's uploads still waiting there. A request `from` an
  /// address that does not count as theirs is held to a stranger's limits; `None` is a file we send
  /// of our own accord. A file they see that is queued or being sent to them already stands for
  /// itself, and is not held to the limits, which count it and so could turn it away.
  async fn decide(
    &self,
    username: &str,
    from: Option<IpAddr>,
    filename: &str,
    sees: &BTreeSet<String>,
  ) -> Result<Decided, Refusal> {
    let located = match self.locate(sees, filename).await.map_err(Refusal::Failed)? {
      Locating::Found(located) => located,
      Locating::NotShared => return Err(Refusal::Peer(NOT_SHARED)),
      Locating::Later => return Err(Refusal::Later),
    };
    let client = self.client().map_err(Refusal::Failed)?;
    let placement = match from {
      Some(from) => self.users.placement_from(&client, username, from).await,
      None => self.users.fetch_placement(&client, username, false).await,
    };
    let options = self.config.current();
    let groups = &options.values.transfers.groups;
    if !placement.privileged && groups.has_no_slots(&placement.queue) {
      self.end_slotless_of(username);
      return Err(Refusal::NoSlots(Box::new(placement)));
    }
    let asked = from.is_some();
    if self
      .sending_already(username, filename, asked)
      .await
      .map_err(Refusal::Failed)?
    {
      return Ok(Decided::Already);
    }
    if placement.privileged {
      debug!(username, "limits bypassed; the user is privileged");
      return Ok(Decided::Accepted(located));
    }
    let now = Utc::now();
    let name = username.to_string();
    let figures = self
      .db
      .read(move |conn| limits::statistics(conn, &name, now))
      .await
      .map_err(|e| {
        Refusal::Failed(format!(
          "the upload figures of {username} were not read: {e}"
        ))
      })?;
    trace!(username, ?figures, "upload figures");
    match limits::refusal(&options.values, &placement.limits, &figures, located.size) {
      // clients ask again after exactly these words, so no reason of a group's replaces them
      Some(reason @ (limits::TOO_MANY_FILES | limits::TOO_MANY_MEGABYTES)) => {
        Err(Refusal::Peer(reason))
      }
      Some(reason) => Err(Refusal::Limit(reason, Box::new(placement))),
      None => Ok(Decided::Accepted(located)),
    }
  }

  /// Where the shared file `filename` is, with its size on disk; not shared when it is in no
  /// share, in a share the groups `sees` do not see, or gone from disk. A local file gone, or
  /// whose size changed, asks the shares for a scan; one that changed is taken at its size on
  /// disk. A relay agent's file is taken at its indexed size when the options trust agents'
  /// listings, else the agent is asked.
  pub(super) async fn locate(
    &self,
    sees: &BTreeSet<String>,
    filename: &str,
  ) -> Result<Locating, String> {
    let view = self.shares.view(sees);
    let resolved = self
      .shares
      .resolve_file(filename, &view)
      .await
      .map_err(|e| format!("the share index could not be read: {e}"))?;
    let Some(resolved) = resolved else {
      if self.agent_away(sees, filename).await {
        return Ok(Locating::Later);
      }
      trace!(filename, "requested file not shared");
      return Ok(Locating::NotShared);
    };
    if resolved.host != LOCAL_HOST {
      return Ok(self.locate_on_agent(filename, resolved).await);
    }
    let size = match tokio::fs::metadata(&resolved.path).await {
      Ok(metadata) if metadata.is_file() => metadata.len(),
      found => {
        if let Some(suppressed) = DRIFTED.allow() {
          let error = found.err().map(|e| e.to_string());
          warn!(
            path = %resolved.path.display(),
            error,
            suppressed,
            "shared file not found on disk; a share scan should be performed"
          );
        }
        self.scan_needed().await;
        return Ok(Locating::NotShared);
      }
    };
    if size != resolved.size {
      if let Some(suppressed) = DRIFTED.allow() {
        warn!(
          path = %resolved.path.display(),
          indexed = resolved.size,
          size,
          suppressed,
          "a shared file's size changed since the scan; a share scan should be performed"
        );
      }
      self.scan_needed().await;
    }
    Ok(Locating::Found(Located { resolved, size }))
  }

  /// The relay agent's file `filename`, `resolved` from its index: not shared when the agent
  /// says it is gone, later when the agent is not ready or does not answer in time.
  async fn locate_on_agent(&self, filename: &str, resolved: Resolved) -> Locating {
    let relay = self
      .relay
      .as_ref()
      .expect("only a relay controller has agents' shares");
    let agent = resolved.host.as_str();
    if !relay.ready(agent) {
      debug!(agent, filename, "the agent holding the file is not ready");
      return Locating::Later;
    }
    if self.trusts_agents {
      let size = resolved.size;
      return Locating::Found(Located { resolved, size });
    }
    let Some((exists, length)) = relay.file_info(agent, filename).await else {
      return Locating::Later;
    };
    if !exists || length == 0 {
      debug!(agent, filename, "file not found on the agent");
      return Locating::NotShared;
    }
    if length != resolved.size {
      warn!(
        agent,
        filename,
        indexed = resolved.size,
        length,
        "an agent's file size differs from the share index; a share scan should be performed"
      );
    }
    Locating::Found(Located {
      resolved,
      size: length,
    })
  }

  /// Whether `filename`, which no loaded share holds, was in the last index of a relay agent
  /// that is away, in a share the groups `sees` see.
  async fn agent_away(&self, sees: &BTreeSet<String>, filename: &str) -> bool {
    match &self.relay {
      Some(relay) => relay.away_holds(filename, &self.shares.view(sees)).await,
      None => false,
    }
  }

  /// Asks the shares for a scan, after a shared file was found missing or changed.
  async fn scan_needed(&self) {
    if let Err(e) = self.shares.request_scan().await {
      warn!(error = %e, "share scan not requested");
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn an_ipv6_prefix_holds_no_more_than_one_addresses_share_of_the_queue() {
    let harness = crate::harness::uploads("").await;
    let uploads = &harness.uploads;
    let ip = |address: &str| address.parse::<IpAddr>().unwrap();
    // names one host made up, each from an address of its own in one /64
    for n in 0..QUEUED_PER_ADDRESS {
      let username = format!("made-up{n}");
      uploads
        .queue
        .enqueue(uuid::Uuid::new_v4(), &username, "file");
      uploads.queued_from(&username, ip(&format!("2001:db8:0:7::{n:x}")));
    }
    assert!(uploads.queue_full("another", ip("2001:db8:0:7:ffff::1")));
    assert!(!uploads.queue_full("another", ip("2001:db8:0:8::1")));
    // the IPv4 peers of a dual-stack listener each count as their own address
    for n in 0..QUEUED_PER_ADDRESS {
      let username = format!("mapped{n}");
      uploads
        .queue
        .enqueue(uuid::Uuid::new_v4(), &username, "file");
      uploads.queued_from(&username, ip("::ffff:198.51.100.7"));
    }
    assert!(uploads.queue_full("another", ip("198.51.100.7")));
    assert!(!uploads.queue_full("another", ip("::ffff:198.51.100.8")));
  }

  #[tokio::test]
  async fn a_user_waits_for_their_own_turn_before_one_of_the_ten() {
    let intake = Arc::new(Intake::default());
    let (first, left) = intake.turn("alice").await;
    assert_eq!(left, 0);
    // alice's second request waits on alice, holding none of the ten
    let second = tokio::spawn({
      let intake = intake.clone();
      async move {
        let (_turn, _) = intake.turn("alice").await;
      }
    });
    tokio::task::yield_now().await;
    // so the other nine are free, and each who takes one finds alice's second still waiting
    let mut others = Vec::new();
    for n in 1..DECIDING {
      let name = format!("user{n}");
      let turn = tokio::time::timeout(std::time::Duration::from_secs(5), intake.turn(&name))
        .await
        .expect("a request waiting for its user holds one of the ten");
      assert_eq!(turn.1, 1, "{name}");
      others.push(turn);
    }
    drop(first);
    second.await.unwrap();
    drop(others);
    let (_bob, left) = intake.turn("bob").await;
    assert_eq!(left, 0);
  }

  #[tokio::test]
  async fn idle_turns_are_collected_and_held_ones_kept() {
    let intake = Intake::default();
    let (held, _) = intake.turn("alice").await;
    {
      let (_done, _) = intake.turn("bob").await;
    }
    intake.collect_idle();
    let turns: Vec<String> = intake.turns.lock().unwrap().keys().cloned().collect();
    assert_eq!(turns, ["alice"]);
    drop(held);
    intake.collect_idle();
    assert!(intake.turns.lock().unwrap().is_empty());
  }

  #[test]
  fn too_many_wait_past_the_backlog_at_the_pace_of_the_last_ones_or_past_the_cap() {
    let intake = Intake::default();
    intake.waiting.store(4, Ordering::Release);
    assert!(intake.overwhelmed().is_none());
    intake.paced(45_001.0);
    assert!(intake.overwhelmed().is_some());
    intake.paced(44_999.0);
    assert!(intake.overwhelmed().is_none(), "the pace is 45 000 ms now");

    let unpaced = Intake::default();
    unpaced.waiting.store(WAITING - 1, Ordering::Release);
    assert!(unpaced.overwhelmed().is_none());
    unpaced.waiting.store(WAITING, Ordering::Release);
    assert!(
      unpaced.overwhelmed().is_some(),
      "no pace before a decided request"
    );
  }
}
