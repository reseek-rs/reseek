//! One try of a download: where in the incomplete file it starts, the client's download with
//! each state written as it comes and the progress at most every [`PROGRESS_EVERY`], the slot
//! it holds once its peer's offer is accepted, and what its outcome means for the record.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use api_types::live::LiveFrame;
use api_types::transfers::{TransferOutcome, TransferStates};
use chrono::Utc;
use reseek_shares::LogLimiter;
use soulseek_client::soulseek_proto::queue_count;
use soulseek_client::transfer::{RequestStyle, Transfer as Snapshot};
use soulseek_client::{Error as ClientError, ErrorKind};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, trace, warn};

use super::away::Heard;
use super::destination::incomplete_path;
use super::starts::{Ask, Slot};
use super::task::{Gate, HARD_LIMIT};
use super::{Downloads, FileRequest};
use reseek_config::enums::RetryPartial;
use reseek_config::mode::to_unix_file_mode;
use reseek_config::safety::Os;
use reseek_files::{WriteGuard, create_file};
use reseek_network::options::request_style;
use reseek_transfer_records::state::{self, State};
use reseek_transfer_records::{PROGRESS_EVERY, Record, store};

/// The smallest size an old 32-bit client reports as 0, one byte short of 2 GiB.
const OVERFLOWED_SIZE: u64 = i32::MAX as u64;

/// Why a download of a file the client already downloads from the same user fails.
pub(super) const DUPLICATE: &str =
  "A duplicate download of the same file to the same user is already registered";

/// How long a file the peer took into its queue holds the slot it asked in when the peer
/// neither offers it nor says its place, from the question to the end of the wait. A peer with
/// a free upload slot offers the file as it takes the request, and one that waits to look at
/// its queue again does so within ten seconds, so an offer is not waited for past that and a
/// margin. A peer that lets the window pass with the question unanswered is not waited for on
/// its next files until it offers one or says a place.
pub(super) const SETTLED_AFTER: Duration = Duration::from_secs(12);

/// How the ask of a file the peer took into its queue settled without an offer.
enum Settled {
  /// the peer said the file's place
  Placed(u32),
  /// the question asked at `asked` was written and never answered
  Unanswered { asked: Instant },
  /// the question was not written, or failed other than by going unanswered, as when the
  /// connection closes under it, so the peer's silence says nothing
  Unasked,
}

/// Progress not written, which a failing database would repeat four times a second.
static PROGRESS_UNWRITTEN: LogLimiter = LogLimiter::new();

/// How a try ended.
pub(super) enum Attempted {
  /// the file arrived; the record is filled in as succeeded, to be written once the file is
  /// moved, and the incomplete file stays marked as written until then
  Succeeded(WriteGuard),
  /// the try failed
  Failed(Failure),
  /// the try ended because its user is offline, which does not count as a try: the download
  /// waits for them to come back
  UserOffline,
  /// the daemon is stopping
  Abandoned,
}

/// Why a try failed: the outcome it ends in, the reason shown, and whether trying again can
/// help.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Failure {
  /// how the download ends if it is not tried again: `Cancelled`, `TimedOut`, `Errored`,
  /// `Rejected` or `Aborted`
  pub outcome: TransferOutcome,
  /// the reason
  pub message: String,
  /// whether another try can succeed
  pub retryable: bool,
}

impl Failure {
  /// An error trying again does not mend.
  pub fn terminal(message: String) -> Self {
    Self {
      outcome: TransferOutcome::Errored,
      message,
      retryable: false,
    }
  }

  /// A cancel.
  pub fn canceled() -> Self {
    Self {
      outcome: TransferOutcome::Cancelled,
      message: reseek_core::wording::CANCELED.to_string(),
      retryable: false,
    }
  }
}

/// Whether an I/O error is one trying again does not mend: a full disk, a refused permission,
/// a read-only filesystem.
fn lasting(error: &io::Error) -> bool {
  matches!(
    error.kind(),
    io::ErrorKind::StorageFull
      | io::ErrorKind::PermissionDenied
      | io::ErrorKind::ReadOnlyFilesystem
  )
}

/// What a client error ending a try means for the download. The peer's refusal, a size
/// dispute, a cancel and a duplicate end it; a timeout, a lost connection, the peer's failure
/// or being offline are tried again, as is a local I/O error that is not lasting.
pub(super) fn failure(error: &ClientError) -> Failure {
  let retry = |outcome, message: String| Failure {
    outcome,
    message,
    retryable: true,
  };
  match error.kind() {
    ErrorKind::Canceled => Failure::canceled(),
    ErrorKind::Timeout => retry(TransferOutcome::TimedOut, error.to_string()),
    ErrorKind::TransferRejected => Failure {
      outcome: TransferOutcome::Rejected,
      message: error
        .reason()
        .map_or_else(|| error.to_string(), str::to_string),
      retryable: false,
    },
    ErrorKind::SizeMismatch => Failure {
      outcome: TransferOutcome::Aborted,
      message: match error.size_mismatch() {
        Some((local, remote)) => {
          format!("the remote size of {remote} does not match expected size {local}")
        }
        None => error.to_string(),
      },
      retryable: false,
    },
    ErrorKind::DuplicateTransfer => Failure::terminal(DUPLICATE.to_string()),
    ErrorKind::Io => Failure {
      outcome: TransferOutcome::Errored,
      message: error.to_string(),
      retryable: !std::error::Error::source(error)
        .and_then(|source| source.downcast_ref::<io::Error>())
        .is_some_and(lasting),
    },
    _ => retry(TransferOutcome::Errored, error.to_string()),
  }
}

/// Settles a size the peer reports differently from ours, for a download of `size` bytes from
/// `start_offset` that the peer reports as `remote`: the peer's is taken when no partial file
/// was resumed, else the download is aborted, the partial left for a later try with the size a
/// fresh search gives. The 0 an old client reports for a file of `OVERFLOWED_SIZE` bytes or
/// more keeps ours.
fn settled_size(size: u64, start_offset: u64, remote: u64) -> Option<u64> {
  if remote == 0 && size >= OVERFLOWED_SIZE {
    return Some(size);
  }
  if start_offset > 0 {
    debug!("a partial file of the size asked for was resumed; the peer's size is refused");
    return None;
  }
  Some(remote)
}

/// Where a try starts in the incomplete file.
#[derive(Debug, PartialEq)]
enum Start {
  /// this many bytes in
  At(u64),
  /// nowhere: the file is whole, every byte having arrived before a stop that came ahead of
  /// its move
  Whole,
}

/// Whether an incomplete file `length` bytes long holds every byte of a file of `size`.
fn whole(length: u64, size: u64) -> bool {
  length != 0 && length == size
}

/// Where a try starts: at the length of a partial file with `partial` set to resume, else at
/// 0. A file as long as `size` is whole; one longer, from a file that changed, is deleted.
async fn start_offset(incomplete: &Path, size: u64, partial: RetryPartial) -> io::Result<Start> {
  let length = match tokio::fs::metadata(incomplete).await {
    Ok(metadata) => metadata.len(),
    Err(e) if e.kind() == io::ErrorKind::NotFound => {
      // a link whose target is gone is an error, not a missing file
      if tokio::fs::symlink_metadata(incomplete).await.is_ok() {
        return Err(io::Error::new(
          io::ErrorKind::NotFound,
          "the incomplete file is a link to nothing",
        ));
      }
      return Ok(Start::At(0));
    }
    Err(e) => return Err(e),
  };
  if length == 0 {
    return Ok(Start::At(0));
  }
  if whole(length, size) {
    info!(size, "incomplete file already whole");
    return Ok(Start::Whole);
  }
  if length > size {
    warn!(
      length,
      size, "partial download longer than the file; starting again"
    );
    tokio::fs::remove_file(incomplete).await?;
    return Ok(Start::At(0));
  }
  match partial {
    RetryPartial::Resume => {
      info!(offset = length, "Resuming download");
      Ok(Start::At(length))
    }
    RetryPartial::Overwrite => {
      info!(length, "Overwriting partial download");
      Ok(Start::At(0))
    }
  }
}

/// Opens the incomplete file at `path` for a try starting at `offset`, once the peer is ready
/// to send: made with `mode` when new, cut at `offset`.
async fn output(path: PathBuf, mode: Option<u32>, offset: u64) -> io::Result<tokio::fs::File> {
  let file = tokio::task::spawn_blocking(move || create_file(&path, mode, offset))
    .await
    .map_err(io::Error::other)??;
  Ok(tokio::fs::File::from_std(file))
}

impl Downloads {
  /// Whether the incomplete file of `file` from `username` is whole already, so its download
  /// needs nothing from the peer.
  pub(super) async fn whole_here(&self, username: &str, file: &FileRequest) -> bool {
    // a name with no incomplete path fails in the download's task
    let Ok((path, _)) = incomplete_path(&self.incomplete, username, &file.filename, Os::CURRENT)
    else {
      return false;
    };
    // a file whose length cannot be read is not taken as whole
    tokio::fs::metadata(&path)
      .await
      .is_ok_and(|metadata| whole(metadata.len(), file.size))
  }

  /// One try of the download `record` into `incomplete`, stopped by `cancel`, or by the
  /// request's hard limit while it holds `gate`; with `offered`, a try that takes the offer its
  /// user made unasked rather than asking for the file. A try of a file `pushed` unasked fails
  /// when the peer names another size than the record's, which is the one its offer was checked
  /// for; any other takes the peer's size. With `ask`, the client is given the download once
  /// the ones of its user granted before it were. `away` follows whether its user is offline:
  /// their going offline since the download last read it stops a try that has not started
  /// moving, and a try they are offline for does not count.
  #[allow(
    clippy::too_many_arguments,
    reason = "a try takes its record, its file, its stops, its turns, how it asks and its user"
  )]
  pub(super) async fn attempt(
    &self,
    record: &mut Record,
    incomplete: &Path,
    cancel: &CancellationToken,
    gate: &mut Option<Gate>,
    offered: bool,
    pushed: bool,
    ask: Option<Ask>,
    away: &mut watch::Receiver<Heard>,
  ) -> Attempted {
    let options = self.config.current().values.clone();
    let download = &options.transfers.download;
    // marked before its length is read, so nothing deletes the partial file in between
    let files = self.files.clone();
    let marked = incomplete.to_path_buf();
    let writing = match tokio::task::spawn_blocking(move || files.writing(&marked)).await {
      Ok(Ok(guard)) => guard,
      // two downloads whose names give one incomplete file; this one waits for its next try
      Ok(Err(e)) => {
        return Attempted::Failed(Failure {
          outcome: TransferOutcome::Errored,
          message: format!("Failed to start the download: {e}"),
          retryable: true,
        });
      }
      Err(e) => {
        return Attempted::Failed(Failure::terminal(format!(
          "the incomplete file was not marked: {e}"
        )));
      }
    };
    let start = match start_offset(incomplete, record.size, download.retry.partial).await {
      Ok(Start::At(start)) => start,
      Ok(Start::Whole) => {
        if !self.hand_over(record.id) {
          return Attempted::Failed(Failure::canceled());
        }
        record
          .enter(State::Completed(TransferOutcome::Succeeded))
          .expect("a download about to be tried has not completed");
        record.bytes_transferred = record.size;
        return Attempted::Succeeded(writing);
      }
      Err(e) => {
        return Attempted::Failed(Failure {
          outcome: TransferOutcome::Errored,
          message: format!("Failed to read the partial file: {e}"),
          retryable: !lasting(&e),
        });
      }
    };
    // validated when the options were loaded
    let mode = download
      .destination
      .permissions
      .mode
      .as_deref()
      .and_then(|text| to_unix_file_mode(text).ok());
    let shown = self.network.shown_speeds();
    let (governor, reporter) = self.network.speeds().download_pace().callbacks();
    let path = incomplete.to_path_buf();
    let request = self
      .network
      .client()
      .download(record.username.clone(), record.filename.clone())
      .size(record.size)
      .start_offset(start)
      .governor(governor)
      .reporter(reporter)
      .request_style(if offered {
        RequestStyle::Offered
      } else {
        request_style(&options)
      });
    let request = if pushed {
      request
    } else {
      request.size_mismatch(|transfer, remote| {
        settled_size(transfer.size, transfer.start_offset, remote)
      })
    };
    let request = request.to_sink(move || output(path, mode, start));
    let stop = cancel.child_token();
    // the client takes a download's place among its user's downloads once it is tracked
    if let Some(ask) = &ask {
      ask.ready().await;
    }
    let started = request.start().await;
    drop(ask);
    // a turn the download no longer holds never fires
    let limited = gate.as_ref().and_then(|g| g.deadline);
    let deadline = tokio::time::sleep_until(
      limited.unwrap_or_else(|| Instant::now() + Duration::from_secs(86_400)),
    );
    tokio::pin!(deadline);
    let throttle = tokio::time::sleep(Duration::ZERO);
    tokio::pin!(throttle);
    let mut throttled = false;
    let mut hard_limited = false;
    let mut went_offline = false;
    let mut ended: Option<Snapshot> = None;
    // the slot it holds once its offer is accepted, to the end of the try
    let mut moving: Option<Slot> = None;
    // the question of its place, which ends its ask once the peer has it queued
    let mut settling: Option<std::pin::Pin<Box<dyn Future<Output = Settled> + Send>>> = None;
    let result = match started {
      Err(error) => Err(error),
      Ok(handle) => {
        // every state the download enters, in order, with its progress between them
        let mut changes = handle.changes();
        // the state of the last snapshot written, so one that only moved bytes is progress
        let mut written = None;
        let mut canceled = false;
        loop {
          let asking = gate.as_ref().is_some_and(|g| g.pending.is_some());
          if !asking {
            // the ask is over; a question still out would take the file's next place answer
            settling = None;
          }
          let queued = matches!(record.state, State::QueuedRemotely { .. });
          if queued && asking && settling.is_none() {
            // a peer that left an earlier ask unsettled is not waited for until it answers
            // again: its slot goes to the next file at once
            if self.away.silent(&record.username) {
              if let Some(gate) = gate {
                gate.pending = None;
              }
              continue;
            }
            settling = Some(self.settling(record, &stop));
          }
          tokio::select! {
            biased;
            () = stop.cancelled(), if !canceled => {
              canceled = true;
              handle.cancel();
            }
            snapshot = changes.next() => {
              let Some(snapshot) = snapshot else { break };
              let terminal = snapshot.state.is_terminal();
              if terminal {
                shown.ended(&snapshot);
              }
              if written != Some(snapshot.state) {
                written = Some(snapshot.state);
                self.state_changed(record, snapshot, gate, &mut moving, &mut ended).await;
              } else if !terminal && !throttled {
                let speed = shown.progressed(&snapshot);
                self.progressed(record, snapshot.bytes_transferred, speed).await;
                throttled = true;
                throttle.as_mut().reset(Instant::now() + PROGRESS_EVERY);
              }
            }
            place = async { settling.as_mut().expect("polled only while set").await },
              if settling.is_some() && gate.as_ref().is_some_and(|g| g.pending.is_some()) =>
            {
              if let Some(gate) = gate {
                gate.pending = None;
              }
              match place {
                Settled::Placed(place) => {
                  self.heard_from(&record.username);
                  self.place_answered(record, place).await;
                }
                Settled::Unanswered { asked } => {
                  if self.away.went_silent(&record.username, asked) {
                    debug!("the peer neither offered the file nor said its place; its next asks hold no slot");
                  }
                }
                Settled::Unasked => {}
              }
            }
            // a user who goes offline before their file moves is waited for; one who offered a
            // file unasked is online
            Ok(()) = away.changed(), if !went_offline && !offered => {
              let asking = matches!(
                record.state,
                State::QueuedLocally { .. } | State::Requested | State::QueuedRemotely { .. }
              );
              if *away.borrow_and_update() != Heard::Nothing && asking {
                debug!(state = %record.state, "the user went offline; the download stops asking");
                went_offline = true;
                stop.cancel();
              }
            }
            () = &mut deadline, if gate.as_ref().is_some_and(|g| g.turn.is_some()) => {
              let history = self.history(record.id).await;
              warn!(
                state = %record.state,
                history,
                "download not queued by the peer within the time limit"
              );
              hard_limited = true;
              gate.take();
              stop.cancel();
            }
            () = &mut throttle, if throttled => throttled = false,
          }
        }
        handle.await
      }
    };
    gate.take();
    drop(moving);
    if self.shutdown.is_cancelled() {
      return Attempted::Abandoned;
    }
    match result {
      // a pause or cancel that came after the last byte, before the hand-over, is kept
      Ok(_) if !self.hand_over(record.id) => Attempted::Failed(Failure::canceled()),
      Ok(transfer) => {
        record.take_figures(&transfer);
        record
          .enter(State::Completed(TransferOutcome::Succeeded))
          .expect("a download being tried has not completed");
        record.size = transfer.size;
        // written once the file is moved, so no reader sees it succeeded without its path
        self
          .telemetry
          .metrics()
          .transfers()
          .downloads
          .succeeded(record.bytes_transferred, record.average_speed);
        info!(
          bytes = record.bytes_transferred,
          speed = record.average_speed,
          "download completed"
        );
        Attempted::Succeeded(writing)
      }
      Err(error) => {
        if let Some(snapshot) = &ended {
          record.take_figures(snapshot);
        }
        debug!(%error, "download try ended");
        let found_offline = error.kind() == ErrorKind::UserOffline;
        if found_offline {
          self.away.heard(&record.username, true);
        }
        let failed = if hard_limited {
          Failure {
            outcome: TransferOutcome::TimedOut,
            message: format!(
              "Download failed to enqueue remotely after hard time limit of {} secs",
              HARD_LIMIT.as_secs()
            ),
            retryable: true,
          }
        } else {
          failure(&error)
        };
        // a try canceled meanwhile ends as the cancel asked
        let offline = (went_offline && !cancel.is_cancelled())
          || (failed.retryable && (found_offline || *away.borrow() != Heard::Nothing));
        // a file moving when its user logs off fails before word of it comes, so the server
        // is asked
        let offline = offline
          || (failed.retryable
            && self
              .check_user(&record.username, download.retry.delay)
              .await
              == Some(true));
        if offline {
          Attempted::UserOffline
        } else {
          Attempted::Failed(failed)
        }
      }
    }
  }

  /// The settling of the ask of `record`, which its peer has taken into its queue: its place
  /// in that queue, asked of the peer, or how the question went once [`SETTLED_AFTER`] passed
  /// without an answer. Stopped with `stop`.
  fn settling(
    &self,
    record: &Record,
    stop: &CancellationToken,
  ) -> std::pin::Pin<Box<dyn Future<Output = Settled> + Send>> {
    let client = self.network.client().clone();
    let (username, filename) = (record.username.clone(), record.filename.clone());
    let stopped = stop.child_token();
    let asked = Instant::now();
    let settled = asked + SETTLED_AFTER;
    Box::pin(async move {
      // the question stops with the try or the window, whichever ends first
      let _stops = stopped.clone().drop_guard();
      let place = async {
        tokio::select! {
          place = client.transfers().place_in_queue(username, filename) => Some(place),
          () = stopped.cancelled() => None,
        }
      };
      // a question that ended early still waits out the window, in which an offer may come; one
      // still out when the window ends may not have been written yet
      let settled_as = match tokio::time::timeout_at(settled, place).await {
        Ok(Some(Ok(place))) => return Settled::Placed(place),
        Ok(Some(Err(e))) if e.kind() == ErrorKind::NoResponse => Settled::Unanswered { asked },
        Ok(None) => Settled::Unasked,
        Ok(Some(Err(e))) => {
          debug!(error = %e, "place in the peer's queue not asked");
          Settled::Unasked
        }
        Err(_) => Settled::Unasked,
      };
      tokio::time::sleep_until(settled).await;
      settled_as
    })
  }

  /// Keeps `place`, the place in its peer's queue the peer answered for `record`, unknown when
  /// the peer sent -1.
  async fn place_answered(&self, record: &mut Record, place: u32) {
    if !matches!(record.state, State::QueuedRemotely { .. }) {
      return;
    }
    let place = queue_count(place);
    record.state = State::QueuedRemotely {
      place_in_queue: place,
    };
    debug!(?place, "place in the peer's queue");
    self.save(record, false).await;
  }

  /// Takes a state the client reported into `record` and writes it; a final state is kept in
  /// `ended` for the task to write with the outcome. A state past the peer's queue ends the
  /// download's turn in `gate`, and an accepted offer its ask and takes a slot into `moving`.
  async fn state_changed(
    &self,
    record: &mut Record,
    snapshot: Snapshot,
    gate: &mut Option<Gate>,
    moving: &mut Option<Slot>,
    ended: &mut Option<Snapshot>,
  ) {
    let state = state::reported(snapshot.state);
    let asking = matches!(
      state,
      TransferStates::QueuedLocally | TransferStates::Requested
    );
    let accepted = matches!(
      state,
      TransferStates::Initializing | TransferStates::InProgress
    );
    if accepted && moving.is_none() {
      *moving = Some(self.starts.moving());
      self.heard_from(&record.username);
    }
    // after the slot is taken, so the ask it ends frees no slot for another
    if let Some(gate) = gate {
      if !asking {
        gate.turn = None;
      }
      if accepted || state.is_completed() {
        gate.pending = None;
      }
    }
    if state.is_completed() {
      *ended = Some(snapshot);
      return;
    }
    // records are left as they are once the daemon stops
    if self.shutdown.is_cancelled() {
      return;
    }
    let previous = record.state.kind();
    if let Err(refused) = record.enter(State::of(state)) {
      return warn!(%refused, "download state not recorded");
    }
    record.take_figures(&snapshot);
    if state == TransferStates::Initializing && previous != state {
      // the server never pushes what a user shares
      self.users.refetch_statistics(&record.username);
    }
    if snapshot.size != record.size {
      info!(
        asked = record.size,
        peer = snapshot.size,
        "download takes the peer's size"
      );
      record.size = snapshot.size;
    }
    if state == TransferStates::QueuedRemotely {
      record.enqueued_at.get_or_insert_with(Utc::now);
    }
    if state == TransferStates::InProgress && previous != state {
      info!(
        start = snapshot.start_offset,
        size = record.size,
        "download started"
      );
    }
    self.save(record, previous != state).await;
  }

  /// Takes word that `username` offered a file or said a file's place, so their asks are waited
  /// for again.
  pub(super) fn heard_from(&self, username: &str) {
    if self.away.answered(username) {
      debug!(
        username,
        "the peer answered again; its asks hold their slot again"
      );
    }
  }

  /// Whether the server says `username` is offline now; none when it cannot be asked or does
  /// not answer. The answer reaches their downloads as the status event every reply makes.
  pub(super) async fn status_offline(&self, username: &str) -> Option<bool> {
    let client = self.network.client();
    if !client.state().is_logged_in() {
      return None;
    }
    match self.users.status_of(client, username).await {
      Ok(status) => Some(status.presence == api_types::users::UserPresence::Offline),
      Err(e) => {
        debug!(username, error = %e, "status of a download's user not read");
        None
      }
    }
  }

  /// The states the download `id` entered, oldest first with when, as one line for a log.
  async fn history(&self, id: uuid::Uuid) -> String {
    match self.db.read(move |conn| store::history(conn, id)).await {
      Ok(states) => states
        .iter()
        .map(|change| format!("{} at {}", change.state, change.at.to_rfc3339()))
        .collect::<Vec<_>>()
        .join("; "),
      Err(e) => format!("not read: {e}"),
    }
  }

  /// Writes and pushes the bytes moved and the speed of a download in progress.
  async fn progressed(&self, record: &mut Record, bytes: u64, speed: f64) {
    if record.state != State::InProgress || self.shutdown.is_cancelled() {
      return;
    }
    record.bytes_transferred = bytes;
    record.average_speed = speed;
    let id = record.id;
    match self
      .db
      .write(move |conn| store::progress(conn, id, bytes, speed))
      .await
    {
      Ok(true) => {
        trace!(bytes, speed, "download progress");
        self
          .live
          .publish(LiveFrame::TransfersUpdated(Box::new(record.transfer())));
      }
      // the record left `InProgress` in the database meanwhile
      Ok(false) => {}
      Err(e) => {
        if let Some(suppressed) = PROGRESS_UNWRITTEN.allow() {
          warn!(error = %e, suppressed, "download progress not written");
        }
      }
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn each_client_error_ends_or_retries_a_download_with_its_outcome_and_reason() {
    use TransferOutcome::{Cancelled, Errored, Rejected, TimedOut};
    use soulseek_client::error::ConnectionKind;
    let io = |kind, message| {
      ClientError::new(ErrorKind::Io, "Failed to write the download")
        .with_source(io::Error::new(kind, message))
    };
    // a message of None is the client's own words
    let cases = [
      (
        ClientError::new(
          ErrorKind::TransferRejected,
          "transfer rejected: File not shared.",
        )
        .with_reason("File not shared."),
        Rejected,
        Some("File not shared."),
        false,
      ),
      (
        ClientError::new(ErrorKind::DuplicateTransfer, "a duplicate of bob's a"),
        Errored,
        Some(DUPLICATE),
        false,
      ),
      (
        ClientError::new(ErrorKind::Canceled, "canceled by the client"),
        Cancelled,
        Some(reseek_core::wording::CANCELED),
        false,
      ),
      (
        ClientError::new(
          ErrorKind::Timeout,
          "the wait timed out after 15000 milliseconds",
        ),
        TimedOut,
        None,
        true,
      ),
      (
        ClientError::new(ErrorKind::UserOffline, "bob"),
        Errored,
        None,
        true,
      ),
      (
        ClientError::new(
          ErrorKind::Connection(ConnectionKind::Read),
          "Remote connection closed",
        ),
        Errored,
        None,
        true,
      ),
      (
        io(io::ErrorKind::StorageFull, "disk full"),
        Errored,
        None,
        false,
      ),
      (
        io(io::ErrorKind::Interrupted, "interrupted"),
        Errored,
        None,
        true,
      ),
    ];
    for (error, outcome, message, retryable) in cases {
      let failure = failure(&error);
      let message = message.map_or_else(|| error.to_string(), str::to_string);
      assert_eq!(
        (failure.outcome, failure.message, failure.retryable),
        (outcome, message, retryable),
        "{error}"
      );
    }
  }

  #[test]
  fn the_peers_size_is_taken_only_without_a_partial() {
    assert_eq!(settled_size(100, 0, 120), Some(120));
    assert!(settled_size(100, 40, 120).is_none());
    assert_eq!(
      settled_size(OVERFLOWED_SIZE, 0, 0),
      Some(OVERFLOWED_SIZE),
      "an old client's 0 for a large file"
    );
    assert_eq!(settled_size(OVERFLOWED_SIZE - 1, 0, 0), Some(0));
  }

  #[tokio::test]
  async fn a_partial_resumes_or_starts_over_and_one_too_long_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.flac");
    let start = |partial| start_offset(&path, 10, partial);
    assert_eq!(start(RetryPartial::Resume).await.unwrap(), Start::At(0));
    std::fs::write(&path, b"1234").unwrap();
    assert_eq!(start(RetryPartial::Resume).await.unwrap(), Start::At(4));
    assert_eq!(start(RetryPartial::Overwrite).await.unwrap(), Start::At(0));
    std::fs::write(&path, b"0123456789").unwrap();
    assert_eq!(start(RetryPartial::Overwrite).await.unwrap(), Start::Whole);
    assert!(path.exists(), "a whole file is kept");
    std::fs::write(&path, b"0123456789a").unwrap();
    assert_eq!(start(RetryPartial::Resume).await.unwrap(), Start::At(0));
    assert!(
      !path.exists(),
      "a file longer than the download is not trusted"
    );
    #[cfg(unix)]
    {
      let link = dir.path().join("link.flac");
      std::os::unix::fs::symlink(dir.path().join("gone"), &link).unwrap();
      assert!(start_offset(&link, 10, RetryPartial::Resume).await.is_err());
    }
  }
}
