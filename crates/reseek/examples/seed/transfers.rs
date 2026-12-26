//! The transfers: albums downloaded from and uploaded to the peers over the last month, each
//! file walked through the states a real one goes through, so its history and times are those
//! the engines write.
//!
//! The daemon ends every unfinished transfer but a paused download when it starts, so the only
//! queued transfers that are still queued once it serves are downloads paused in
//! `Queued, Locally`. The ones seeded as waiting for the peer or for a slot are ended here the
//! way a start ends them, which leaves them as a stop in the middle of them does: errored with
//! "Application shut down", the downloads among them waiting for a login to go on.

use std::path::Path;

use api_types::transfers::TransferOutcome;
use chrono::{DateTime, Duration, Utc};
use rand::RngExt;
use rand::rngs::StdRng;
use reseek_shares::db::{Database, DbError};
use reseek_transfer_records::record::USER_OFFLINE;
use reseek_transfer_records::state::State;
use reseek_transfer_records::store::{self, Saved};
use reseek_transfer_records::{Record, cleanup};

use crate::names::{self, Album, Peer, Track, between, pick};

/// How many files go each way.
const FILES: usize = 5_000;

/// How far back the transfers go.
const DAYS: i64 = 30;

/// Why the peer refused a download.
const REJECTIONS: &[&str] = &["File not shared.", "Queue full", "Too many files", "Banned"];

/// Why a transfer failed once it was under way.
const ERRORS: &[&str] = &[
  "Connection reset by peer",
  "The peer closed the connection",
  "Remote file error",
];

/// What becomes of an album.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
  /// every file is tried, and a few fail
  Ran,
  /// the peer was gone: every file timed out
  Unreachable,
  /// canceled here while most files still waited
  Canceled,
  /// a download paused here part way
  Paused,
  /// still waiting when the daemon stopped
  Interrupted,
}

/// A transfer as it was asked for, and as it was after each state it entered.
struct Planned {
  asked: Record,
  steps: Vec<(DateTime<Utc>, Record)>,
}

impl Planned {
  fn new(asked: Record) -> Self {
    Self {
      asked,
      steps: Vec::new(),
    }
  }

  /// The transfer as it is so far.
  fn last(&self) -> &Record {
    self.steps.last().map_or(&self.asked, |(_, record)| record)
  }

  /// Moves the transfer to `state` at `at`, then sets what that state brought with `figures`.
  fn enter(&mut self, state: State, at: DateTime<Utc>, figures: impl FnOnce(&mut Record)) {
    // each step is written whole, so each keeps the record as it was then
    let mut record = self.last().clone();
    if state.is_completed() {
      record.ended_at = Some(at);
    }
    record
      .enter(state)
      .expect("the seeded steps are moves the state machine allows");
    figures(&mut record);
    self.steps.push((at, record));
  }

  /// The bytes are flowing from `at`.
  fn start(&mut self, at: DateTime<Utc>) {
    self.enter(State::Initializing, at - Duration::seconds(1), |_| {});
    self.enter(State::InProgress, at, |record| {
      record.started_at = Some(at);
      record.attempts = 1;
    });
  }

  /// Ends the transfer at `at` after `bytes` of it at `speed` bytes per second.
  fn end(
    &mut self,
    outcome: TransferOutcome,
    at: DateTime<Utc>,
    bytes: u64,
    speed: f64,
    reason: Option<&str>,
  ) {
    self.enter(State::Completed(outcome), at, |record| {
      record.bytes_transferred = bytes;
      record.average_speed = speed;
      record.exception = reason.map(str::to_string);
    });
  }
}

/// What was written.
pub struct Seeded {
  pub downloads: usize,
  pub uploads: usize,
  /// downloads left paused in `Queued, Locally`
  pub paused: usize,
  /// transfers ended as a stop in the middle of them ends them
  pub interrupted: usize,
  /// the transfers that succeeded, newest last, for the events of their ends
  pub succeeded: Vec<Record>,
}

/// How long `bytes` take at `speed` bytes per second, a second at least.
fn taking(bytes: u64, speed: f64) -> Duration {
  Duration::milliseconds(((bytes as f64 / speed) * 1000.0) as i64).max(Duration::seconds(1))
}

/// How long an album's files take together at most, so one asked for [`SETTLED`] ago has ended.
const ALBUM_TAKES: Duration = Duration::minutes(90);

/// How long ago the newest album was asked for: the wait before its first file, the files and
/// the pauses between them fit in it.
const SETTLED: Duration = Duration::hours(3);

/// `speed` in bytes per second, or the slowest speed `album` still ends in [`ALBUM_TAKES`] at
/// when that is faster.
fn fitting(album: &Album, speed: f64) -> f64 {
  let bytes: u64 = album.tracks.iter().map(|track| track.size).sum();
  speed.max(bytes as f64 / ALBUM_TAKES.as_seconds_f64())
}

/// One file's transfer, started no sooner than `free`, when the transfer before it ended.
/// Returns when this one ended, for the next.
fn run_file(
  rng: &mut StdRng,
  planned: &mut Planned,
  free: DateTime<Utc>,
  speed: f64,
  fails: bool,
) -> DateTime<Utc> {
  let size = planned.asked.size;
  let start = free + Duration::seconds(rng.random_range(1..4));
  if !fails {
    planned.start(start);
    let end = start + taking(size, speed);
    planned.end(TransferOutcome::Succeeded, end, size, speed, None);
    return end;
  }
  match rng.random_range(0..3) {
    0 => {
      let end = start + Duration::seconds(30);
      planned.enter(State::Initializing, start, |_| {});
      planned.end(
        TransferOutcome::TimedOut,
        end,
        0,
        0.0,
        Some("The peer did not connect in time"),
      );
      end
    }
    1 => {
      planned.start(start);
      let bytes = rng.random_range(0..size);
      let end = start + taking(bytes, speed);
      let reason = *pick(rng, ERRORS);
      planned.end(TransferOutcome::Errored, end, bytes, speed, Some(reason));
      end
    }
    _ => {
      planned.start(start);
      let bytes = rng.random_range(0..size);
      let end = start + taking(bytes, speed);
      planned.end(TransferOutcome::Cancelled, end, bytes, speed, None);
      end
    }
  }
}

/// The files of `album` downloaded from `peer`, asked for at `asked` in one job.
fn download_album(
  rng: &mut StdRng,
  peer: &Peer,
  album: &Album,
  asked: DateTime<Utc>,
  fate: Fate,
  downloads: &Path,
) -> Vec<Planned> {
  let job = names::id(rng);
  let folder = album.folder(&peer.root);
  let speed = fitting(album, f64::from(peer.speed) * rng.random_range(0.4..1.1));
  let queued = asked + Duration::seconds(rng.random_range(1..6));
  let mut free = queued + Duration::seconds(rng.random_range(0..1_800));
  let files = album.tracks.len();
  // an album canceled, paused or cut off got through its first few files before
  let reached = rng.random_range(0..=files / 4);
  album
    .tracks
    .iter()
    .enumerate()
    .map(|(index, track)| {
      let mut planned = Planned::new(Record {
        id: names::id(rng),
        job_id: Some(job),
        folder: Some(folder.clone()),
        requested_at: asked + Duration::milliseconds(index as i64),
        ..Record::download(&peer.username, &album.path(&peer.root, track), track.size)
      });
      if fate == Fate::Unreachable {
        let end = asked + Duration::seconds(rng.random_range(30..90));
        let offline = Some("The peer did not connect in time");
        planned.end(TransferOutcome::TimedOut, end, 0, 0.0, offline);
        return planned;
      }
      planned.enter(State::Requested, asked + Duration::seconds(1), |_| {});
      if fate == Fate::Ran && rng.random_bool(0.015) {
        let reason = *pick(rng, REJECTIONS);
        planned.end(TransferOutcome::Rejected, queued, 0, 0.0, Some(reason));
        return planned;
      }
      let place = u32::try_from(index).unwrap_or(u32::MAX) + rng.random_range(1..40);
      let waiting = State::QueuedRemotely {
        place_in_queue: Some(place),
      };
      planned.enter(waiting, queued, |record| record.enqueued_at = Some(queued));
      let stopped = free + Duration::seconds(5);
      match fate {
        Fate::Ran => {
          let fails = rng.random_bool(0.03);
          free = run_file(rng, &mut planned, free, speed, fails);
        }
        _ if index < reached => free = run_file(rng, &mut planned, free, speed, false),
        Fate::Canceled => planned.end(TransferOutcome::Cancelled, stopped, 0, 0.0, None),
        Fate::Paused => {
          // the file that was moving keeps what arrived
          let arrived = if index == reached {
            planned.start(free);
            rng.random_range(0..track.size)
          } else {
            0
          };
          planned.enter(State::WAITING, stopped, |record| {
            record.paused = true;
            record.bytes_transferred = arrived;
          });
        }
        // every third one waits here for its user, the others in the peer's queue
        Fate::Interrupted if index % 3 == 0 => planned.enter(State::WAITING, stopped, |record| {
          record.waiting_for_user = true;
          record.exception = Some(USER_OFFLINE.to_string());
        }),
        Fate::Interrupted => {}
        Fate::Unreachable => unreachable!("an unreachable peer's files ended above"),
      }
      if planned.last().state == State::Completed(TransferOutcome::Succeeded) {
        let path = downloads
          .join(&album.artist)
          .join(&album.title)
          .join(&track.name);
        let moved = planned.steps.last_mut().expect("it ended in a step");
        moved.1.local_path = Some(path.display().to_string());
      }
      planned
    })
    .collect()
}

/// The files of `album`, which we share, uploaded to `peer`, who asked for them at `asked`.
fn upload_album(
  rng: &mut StdRng,
  peer: &Peer,
  album: &Album,
  asked: DateTime<Utc>,
  fate: Fate,
) -> Vec<Planned> {
  // our upload speed, shared with whoever else is being sent to
  let speed = fitting(album, rng.random_range(150_000.0..4_000_000.0));
  let mut free = asked + Duration::seconds(rng.random_range(0..3_600));
  let reached = rng.random_range(0..=album.tracks.len() / 4);
  album
    .tracks
    .iter()
    .enumerate()
    .map(|(index, track): (usize, &Track)| {
      let at = asked + Duration::milliseconds(index as i64);
      let mut planned = Planned::new(Record {
        id: names::id(rng),
        requested_at: at,
        enqueued_at: Some(at),
        ..Record::upload(&peer.username, &album.path("Music", track), track.size)
      });
      let stopped = free + Duration::seconds(5);
      match fate {
        Fate::Ran => {
          let fails = rng.random_bool(0.04);
          free = run_file(rng, &mut planned, free, speed, fails);
        }
        Fate::Unreachable => {
          let end = at + Duration::seconds(rng.random_range(30..90));
          let gone = Some("The peer did not connect in time");
          planned.end(TransferOutcome::TimedOut, end, 0, 0.0, gone);
        }
        Fate::Canceled | Fate::Interrupted if index < reached => {
          free = run_file(rng, &mut planned, free, speed, false);
        }
        Fate::Canceled => planned.end(TransferOutcome::Cancelled, stopped, 0, 0.0, None),
        Fate::Interrupted => {}
        Fate::Paused => unreachable!("only a download is paused"),
      }
      planned
    })
    .collect()
}

/// A fate for an album asked for at `asked`: only a recent one may still be going on.
fn fate(rng: &mut StdRng, asked: DateTime<Utc>, now: DateTime<Utc>, download: bool) -> Fate {
  let recent = now - asked < Duration::days(7);
  match rng.random_range(0..100) {
    0..30 if recent && download => Fate::Paused,
    30..50 if recent => Fate::Interrupted,
    90..94 => Fate::Unreachable,
    94..97 => Fate::Canceled,
    _ => Fate::Ran,
  }
}

/// Albums transferred one way, about [`FILES`] files of them, in the order they were asked for,
/// the last of them asked for [`SETTLED`] before `now`.
fn plan(
  rng: &mut StdRng,
  peers: &[Peer],
  now: DateTime<Utc>,
  mut album_of: impl FnMut(&mut StdRng, &Peer, &Album, DateTime<Utc>) -> Vec<Planned>,
) -> Vec<Planned> {
  let latest = now - SETTLED;
  // albums hold 14 files on average
  let mut asked: Vec<DateTime<Utc>> = (0..FILES / 14)
    .map(|_| between(rng, now - Duration::days(DAYS), latest))
    .collect();
  asked.sort_unstable();
  let mut planned = Vec::with_capacity(FILES);
  for at in asked {
    let album = names::album(rng);
    let peer = pick(rng, peers);
    planned.extend(album_of(rng, peer, &album, at));
  }
  planned
}

/// Writes about [`FILES`] downloads and as many uploads between us and `peers`, the downloads'
/// files under `downloads`.
pub async fn seed(
  db: &Database,
  rng: &mut StdRng,
  peers: &[Peer],
  now: DateTime<Utc>,
  downloads: &Path,
) -> Result<Seeded, DbError> {
  let mut down = plan(rng, peers, now, |rng, peer, album, at| {
    let fate = fate(rng, at, now, true);
    download_album(rng, peer, album, at, fate, downloads)
  });
  for (transfer, position) in down.iter_mut().zip(1u32..) {
    transfer.asked.queue_position = Some(f64::from(position));
  }
  let up = plan(rng, peers, now, |rng, peer, album, at| {
    let fate = fate(rng, at, now, false);
    upload_album(rng, peer, album, at, fate)
  });
  let mut seeded = Seeded {
    downloads: down.len(),
    uploads: up.len(),
    paused: 0,
    interrupted: 0,
    succeeded: Vec::new(),
  };
  let mut all = down;
  all.extend(up);
  for transfer in &all {
    let last = transfer.last();
    if last.paused {
      seeded.paused += 1;
    } else if last.state == State::Completed(TransferOutcome::Succeeded) {
      seeded.succeeded.push(last.clone());
    }
  }
  seeded.succeeded.sort_by_key(|record| record.ended_at);
  db.write(move |conn| {
    let tx = conn.transaction()?;
    for transfer in &all {
      store::insert(&tx, &transfer.asked)?;
      for (at, record) in &transfer.steps {
        store::entered(&tx, record.id, record.state.kind(), *at)?;
        let saved = store::save(&tx, record)?;
        assert_eq!(
          saved,
          Saved::Written,
          "a seeded step of the {:?} {} was not written",
          record.direction,
          record.id
        );
      }
    }
    tx.commit()
  })
  .await?;
  seeded.interrupted = cleanup::end_unfinished(db).await?;
  Ok(seeded)
}
