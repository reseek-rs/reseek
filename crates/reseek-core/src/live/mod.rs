//! The event stream's hub: every frame published gets the next sequence number, is written once
//! as server-sent-event text, kept a while for streams that reconnect, and queued for each
//! open stream that follows one of its topics. A frame's id is the hub's epoch, new each time
//! the daemon starts, and its sequence number, so a stream resumes only within one run.
//!
//! Frames are published with [`Live::publish`]. A stream registers with [`Live::open`], which
//! also decides whether a stream that reconnects can be given what it missed.

mod stream;
pub mod topics;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use api_types::live::LiveFrame;
use bytes::Bytes;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{error, trace, trace_span};

use stream::Queue;
pub use stream::{Revalidate, body};
pub use topics::Topic;

use reseek_shares::lock;

/// How many published frames are kept for streams that reconnect.
const RING_FRAMES: usize = 4096;

/// How long a published frame is kept for streams that reconnect.
const RING_AGE: Duration = Duration::from_secs(60);

/// How long a stream opened at the cap waits for another of its holder's to close.
const CAP_WAIT: Duration = Duration::from_secs(2);

/// The event stream's hub. Cloning gives another handle to the same hub.
#[derive(Clone)]
pub struct Live {
  hub: Arc<Hub>,
}

struct Hub {
  state: Mutex<HubState>,
  /// this run of the hub, which every frame id starts with
  epoch: String,
  /// canceled when the daemon shuts down, which closes every stream
  cancel: CancellationToken,
  /// who has a stream open, changed under the state's lock as streams open and close
  audience: watch::Sender<Audience>,
  /// marked whenever a session or token ends or the configuration changes, so every stream
  /// checks its credential at once
  credentials: watch::Sender<()>,
  /// woken whenever a stream closes and gives back its place under the cap
  freed: Notify,
}

/// Who has an event stream open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Audience {
  /// the streams of people at the UI, not of a stored credential such as an API key
  pub people: u32,
  /// the streams that follow the public room feed
  pub public_rooms: u32,
}

struct HubState {
  /// the sequence number of the last frame published, 0 before the first
  last: u64,
  /// the sequence number of the last frame dropped from the ring
  evicted_through: u64,
  ring: VecDeque<Arc<Published>>,
  streams: HashMap<u64, Open>,
  next_stream: u64,
  /// open streams by whom the cap counts them against
  per_principal: HashMap<String, u32>,
  /// the data of the last `metrics.update`, which is sent again only when it changed
  last_metrics: Option<String>,
}

impl HubState {
  /// A hub with nothing published.
  fn new() -> Self {
    Self {
      last: 0,
      evicted_through: 0,
      ring: VecDeque::new(),
      streams: HashMap::new(),
      next_stream: 0,
      per_principal: HashMap::new(),
      last_metrics: None,
    }
  }
}

/// An open stream as the hub keeps it.
struct Open {
  queue: Arc<Queue>,
  /// whom the stream cap counts it against
  holder: String,
  /// opened by someone at the UI rather than by a stored credential
  person: bool,
}

impl Open {
  /// What the stream adds to the audience.
  fn counts(&self) -> Audience {
    Audience {
      people: u32::from(self.person),
      public_rooms: u32::from(self.queue.follows(&[Topic::PublicRooms])),
    }
  }
}

/// A frame as published: its number, its topics and its text, shared by every stream.
pub struct Published {
  seq: u64,
  at: Instant,
  topics: Vec<Topic>,
  /// an `application.state` frame, which a later one makes obsolete
  state: bool,
  block: Bytes,
}

/// A stream asking to be registered.
pub struct Opening {
  /// the topics it follows
  pub topics: Vec<Topic>,
  /// whom the stream cap counts it against: the principal's subject, with the client's address
  /// for a trusted network
  pub holder: String,
  /// how many streams one principal may hold
  pub limit: u32,
  /// the last sequence number the client saw in this run, when it is reconnecting; see
  /// [`Live::seen`]
  pub last_seen: Option<u64>,
  /// it follows the close of another of the holder's streams, so at the cap it waits for that
  /// close to be seen
  pub reopen: bool,
  /// opened by someone at the UI rather than by a stored credential
  pub person: bool,
}

/// A registered stream.
pub struct Registered {
  queue: Arc<Queue>,
  /// whether the frames since `last_seen` are queued, so snapshots are not needed
  pub resumed: bool,
  /// the sequence number the stream's first frames carry: `last_seen` when resumed, else the
  /// last frame published before the stream registered
  pub at: u64,
  /// the stream's number, which its hello carries and its topics are changed by
  pub id: u64,
  hub: Arc<Hub>,
}

impl Drop for Registered {
  fn drop(&mut self) {
    let mut hub = self.hub.lock();
    let open = hub
      .streams
      .remove(&self.id)
      .expect("a registered stream is kept until it drops");
    if let Some(count) = hub.per_principal.get_mut(&open.holder) {
      *count -= 1;
      if *count == 0 {
        hub.per_principal.remove(&open.holder);
      }
    }
    let counts = open.counts();
    self.hub.audience.send_if_modified(|audience| {
      audience.people -= counts.people;
      audience.public_rooms -= counts.public_rooms;
      counts != Audience::default()
    });
    self.hub.freed.notify_waiters();
  }
}

/// The principal already holds as many streams as it may.
#[derive(Debug)]
pub struct TooManyStreams;

impl Live {
  /// A hub whose streams say goodbye and close when `cancel` is canceled.
  pub fn new(cancel: CancellationToken) -> Self {
    Self {
      hub: Arc::new(Hub {
        state: Mutex::new(HubState::new()),
        epoch: format!("{:016x}", rand::random::<u64>()),
        cancel,
        audience: watch::Sender::new(Audience::default()),
        credentials: watch::Sender::new(()),
        freed: Notify::new(),
      }),
    }
  }

  /// Sends `frame` to every stream that follows one of its topics.
  pub fn publish(&self, frame: LiveFrame) {
    let topics = topics::routes(&frame);
    if topics.is_empty() {
      error!("a control frame was published; streams write those themselves");
      return;
    }
    // no span for a log record's frame: a line timing it would itself be a log record
    let _span = (!topics.contains(&Topic::Logs)).then(|| trace_span!("live_publish").entered());
    let (kind, data) = match parts(&frame) {
      Ok(parts) => parts,
      Err(e) => {
        error!(error = %e, "a frame could not be written as JSON");
        return;
      }
    };
    let state = matches!(frame, LiveFrame::ApplicationState(_));
    let mut hub = self.hub.lock();
    if matches!(frame, LiveFrame::MetricsUpdate(_)) {
      if hub.last_metrics.as_deref() == Some(data.as_str()) {
        return;
      }
      hub.last_metrics = Some(data.clone());
    }
    hub.last += 1;
    let seq = hub.last;
    let published = Arc::new(Published {
      seq,
      at: Instant::now(),
      block: block(&self.hub.id(seq), &kind, &data),
      topics,
      state,
    });
    // a trace line per log record would itself be a log record, without end
    if !published.topics.contains(&Topic::Logs) {
      trace!(seq, kind, "frame published");
    }
    hub.ring.push_back(published.clone());
    hub.evict();
    for open in hub.streams.values() {
      if open.queue.follows(&published.topics) {
        open.queue.push(published.clone());
      }
    }
  }

  /// Has the open stream `id` of `holder` follow `topics` from now on, and gives those it did
  /// not follow before; none when `holder` has no such stream open.
  pub fn follow(&self, id: u64, holder: &str, topics: Vec<Topic>) -> Option<Vec<Topic>> {
    let hub = self.hub.lock();
    let open = hub.streams.get(&id).filter(|open| open.holder == holder)?;
    let before = open.counts();
    let added = open.queue.follow(topics);
    let after = open.counts();
    self.hub.audience.send_if_modified(|audience| {
      audience.public_rooms = audience.public_rooms - before.public_rooms + after.public_rooms;
      before != after
    });
    Some(added)
  }

  /// Sends `frames` to the open stream `id` alone, after what is queued for it: the snapshots of
  /// topics it has just begun to follow. They carry the id of the last frame published, so a
  /// stream that resumes from one misses nothing.
  pub fn send(&self, id: u64, frames: &[LiveFrame]) {
    let hub = self.hub.lock();
    let Some(open) = hub.streams.get(&id) else {
      // the stream closed while its snapshots were made
      return;
    };
    for frame in frames {
      let (kind, data) = match parts(frame) {
        Ok(parts) => parts,
        Err(e) => {
          error!(error = %e, "a frame could not be written as JSON");
          continue;
        }
      };
      open.queue.push(Arc::new(Published {
        seq: hub.last,
        at: Instant::now(),
        block: block(&self.hub.id(hub.last), &kind, &data),
        topics: topics::routes(frame),
        state: matches!(frame, LiveFrame::ApplicationState(_)),
      }));
    }
  }

  /// This run of the hub, which every frame id starts with.
  pub fn epoch(&self) -> &str {
    &self.hub.epoch
  }

  /// The sequence number in the frame id `id` when this run of the hub gave it; none for an id
  /// of an earlier run or one that is not a frame id.
  pub fn seen(&self, id: &str) -> Option<u64> {
    let (epoch, seq) = id.split_once('-')?;
    if epoch != self.hub.epoch {
      return None;
    }
    seq.parse().ok()
  }

  /// Whether an open stream follows `topic`.
  pub fn followed(&self, topic: Topic) -> bool {
    let topic = [topic];
    let hub = self.hub.lock();
    hub.streams.values().any(|open| open.queue.follows(&topic))
  }

  /// Has every open stream check its credential now rather than at its next turn, for when a
  /// session or token ended or the configuration changed what one may do: the streams that lost
  /// their way in close at once.
  pub fn credentials_changed(&self) {
    self.hub.credentials.send_modify(|()| {});
  }

  /// Who has a stream open; a receiver is woken only when a count changed.
  pub fn audience(&self) -> watch::Receiver<Audience> {
    self.hub.audience.subscribe()
  }

  /// Registers a stream. When it saw a frame that is still kept, everything for its topics
  /// since then is queued for it and it needs no snapshots. A reopen at the cap waits up to
  /// `CAP_WAIT` for a stream to close: the client closed its old one on another connection,
  /// which the daemon may see after the new request. Any other open at the cap is refused.
  pub async fn open(&self, mut opening: Opening) -> Result<Registered, TooManyStreams> {
    let deadline = Instant::now() + CAP_WAIT;
    loop {
      // made before the count is read, so a close in between still wakes it
      let freed = self.hub.freed.notified();
      opening = match self.register(opening) {
        Ok(registered) => return Ok(registered),
        Err(opening) if opening.reopen => opening,
        Err(_) => return Err(TooManyStreams),
      };
      trace!(
        holder = opening.holder,
        "event stream waits for a place under the cap"
      );
      tokio::select! {
        () = self.hub.cancel.cancelled() => return Err(TooManyStreams),
        waited = tokio::time::timeout_at(deadline, freed) => {
          if waited.is_err() {
            return Err(TooManyStreams);
          }
        }
      }
    }
  }

  /// Registers a stream now, or gives `opening` back when its holder is at the cap.
  fn register(&self, opening: Opening) -> Result<Registered, Opening> {
    let mut guard = self.hub.lock();
    let hub = &mut *guard;
    let count = hub.per_principal.entry(opening.holder.clone()).or_default();
    if *count >= opening.limit {
      return Err(opening);
    }
    *count += 1;
    hub.evict();
    let queue = Arc::new(Queue::new(opening.topics));
    let resumed = match opening.last_seen {
      Some(seen) if seen >= hub.evicted_through && seen <= hub.last => hub
        .ring
        .iter()
        .filter(|p| p.seq > seen && queue.follows(&p.topics))
        .all(|p| queue.push(p.clone())),
      _ => false,
    };
    if !resumed {
      queue.clear();
    }
    let at = match opening.last_seen {
      Some(seen) if resumed => seen,
      _ => hub.last,
    };
    hub.next_stream += 1;
    let id = hub.next_stream;
    let open = Open {
      queue: queue.clone(),
      holder: opening.holder,
      person: opening.person,
    };
    let counts = open.counts();
    hub.streams.insert(id, open);
    // a stream that adds nobody, such as a script's, changes nothing anyone waits on
    self.hub.audience.send_if_modified(|audience| {
      audience.people += counts.people;
      audience.public_rooms += counts.public_rooms;
      counts != Audience::default()
    });
    Ok(Registered {
      queue,
      resumed,
      at,
      id,
      hub: self.hub.clone(),
    })
  }
}

impl Hub {
  fn lock(&self) -> MutexGuard<'_, HubState> {
    lock(&self.state)
  }

  /// The id of the frame numbered `seq` in this run.
  fn id(&self, seq: u64) -> String {
    format!("{}-{seq}", self.epoch)
  }
}

impl HubState {
  /// Drops the frames past the ring's size or age.
  fn evict(&mut self) {
    let now = Instant::now();
    while let Some(oldest) = self.ring.front() {
      if self.ring.len() <= RING_FRAMES && now.duration_since(oldest.at) <= RING_AGE {
        break;
      }
      self.evicted_through = oldest.seq;
      self.ring.pop_front();
    }
  }
}

/// A frame's `type` and its `data` as JSON text.
fn parts(frame: &LiveFrame) -> Result<(String, String), serde_json::Error> {
  let serde_json::Value::Object(mut object) = serde_json::to_value(frame)? else {
    unreachable!("a tagged enum is written as an object");
  };
  let kind = match object.remove("type") {
    Some(serde_json::Value::String(kind)) => kind,
    _ => unreachable!("a tagged enum has its tag"),
  };
  let data = object.remove("data").unwrap_or(serde_json::Value::Null);
  Ok((kind, serde_json::to_string(&data)?))
}

/// One server-sent event: its id, its type and its data.
fn block(id: &str, kind: &str, data: &str) -> Bytes {
  Bytes::from(format!("id: {id}\nevent: {kind}\ndata: {data}\n\n"))
}

impl Registered {
  /// `frame` as a server-sent event with the id of the frame numbered `seq`, for the frames a
  /// stream writes itself.
  pub fn render(&self, seq: u64, frame: &LiveFrame) -> Result<Bytes, serde_json::Error> {
    let (kind, data) = parts(frame)?;
    Ok(block(&self.hub.id(seq), &kind, &data))
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn opening(reopen: bool) -> Opening {
    Opening {
      topics: vec![Topic::Application],
      holder: "alice".into(),
      limit: 1,
      last_seen: None,
      reopen,
      person: false,
    }
  }

  #[tokio::test(start_paused = true)]
  async fn a_reopen_at_the_cap_takes_the_place_a_closing_stream_gives_back() {
    let live = Live::new(CancellationToken::new());
    let held = live.open(opening(false)).await.unwrap();
    let waiting = tokio::spawn({
      let live = live.clone();
      async move { live.open(opening(true)).await }
    });
    tokio::time::sleep(CAP_WAIT / 2).await;
    assert!(!waiting.is_finished(), "refused while a place may free");
    drop(held);
    let _second = waiting
      .await
      .unwrap()
      .expect("the place given back is taken");
    let started = Instant::now();
    assert!(live.open(opening(true)).await.is_err());
    assert_eq!(
      started.elapsed(),
      CAP_WAIT,
      "refused once no place freed in time"
    );
  }

  #[tokio::test(start_paused = true)]
  async fn an_open_at_the_cap_that_closed_nothing_is_refused_at_once() {
    let live = Live::new(CancellationToken::new());
    let _held = live.open(opening(false)).await.unwrap();
    let started = Instant::now();
    assert!(live.open(opening(false)).await.is_err());
    assert_eq!(started.elapsed(), Duration::ZERO);
  }

  #[tokio::test(start_paused = true)]
  async fn a_reopen_waiting_at_the_cap_is_refused_at_shutdown() {
    let shutdown = CancellationToken::new();
    let live = Live::new(shutdown.clone());
    let _held = live.open(opening(false)).await.unwrap();
    let waiting = tokio::spawn({
      let live = live.clone();
      async move { live.open(opening(true)).await.is_err() }
    });
    tokio::time::sleep(CAP_WAIT / 4).await;
    let started = Instant::now();
    shutdown.cancel();
    assert!(waiting.await.unwrap());
    assert_eq!(started.elapsed(), Duration::ZERO);
  }
}
