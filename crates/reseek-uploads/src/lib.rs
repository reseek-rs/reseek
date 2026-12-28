//! The upload engine: what we do when another user asks for one of our files. A request is
//! checked at the network's edge, then decided here, one at a time per user: the file must be
//! shared and on disk, and the user's group and limits must allow it. An accepted request is
//! recorded, put in the queue, and handed to a task that runs the client's upload once the
//! queue gives it a slot, its bytes paced by its group's speed limit.
//!
//! [`Uploads`] keeps every running upload's cancel handle, keyed by its id, from the moment its
//! record is written until its task has written how it ended. Every record written is pushed
//! to the `transfers` topic. Uploads do not outlive the daemon: a stop ends the ones still
//! queued or running, and their users ask again.

#![warn(missing_docs)]

mod enqueue;
mod governor;
#[cfg(test)]
mod harness;
mod intake;
mod limits;
mod queue;
mod service;
mod task;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use api_types::live::LiveFrame;
use api_types::transfers::{TransferDirection, TransferOutcome, TransferStates};
use cascade::Watcher;
use reseek_shares::lock;
use soulseek_client::Client;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use tracing::{Instrument, debug, info, info_span, warn};
use uuid::Uuid;

use governor::Governor;
use intake::Intake;
pub use intake::{ENQUEUE_FAILED, NotQueued, OVERWHELMED, QUEUE_FULL};
pub use queue::Forecast;
use queue::UploadQueue;
use reseek_config::Options;
use reseek_core::error::ServiceError;
use reseek_core::events::EventBus;
use reseek_core::live::Live;
use reseek_network::Network;
use reseek_relay::Controller;
use reseek_shares::Shares;
use reseek_shares::db::{Database, DbError};
use reseek_telemetry::Telemetry;
use reseek_transfer_records::sent::SentTotals;
use reseek_transfer_records::shown::ShownSpeeds;
use reseek_transfer_records::{BLOCKED, Record, STOPPING, removal, store};
use reseek_users::Directory;

/// Why an upload fails once the client is gone, as the daemon stops.
const SHUT_DOWN: &str = "the client has been shut down";

/// Why an upload waiting in the queue of a group with no upload slots ends.
const NO_SLOTS: &str = "No upload slots";

/// The answer to a call for the upload `id` to `username` when there is none.
fn not_found(username: &str, id: Uuid) -> ServiceError {
  ServiceError::not_found(format!("No upload {id} to {username}"))
}

/// What is kept for an upload whose task runs.
struct InFlight {
  /// stops the upload wherever it is
  cancel: CancellationToken,
  /// remove the record from the listings once it has ended
  remove: bool,
  /// why it was canceled, when not by a plain cancel
  reason: Option<&'static str>,
  /// the client's upload ended, before the task has written how
  ended: bool,
  /// its user asked for the file, by a request of theirs, rather than our sending it unasked
  asked: bool,
  /// its file was no longer shared to its user when its slot came
  gone: bool,
}

/// The upload engine.
pub struct Uploads {
  this: Weak<Uploads>,
  db: Database,
  config: Watcher<Options>,
  /// the client, while the daemon runs
  network: Weak<Network>,
  users: Arc<Directory>,
  shares: Arc<Shares>,
  events: EventBus,
  live: Live,
  telemetry: Arc<Telemetry>,
  /// the relay controller, which serves the files of its agents, when relay mode is on
  relay: Option<Arc<Controller>>,
  /// an agent's file is taken as its index has it, without asking the agent
  trusts_agents: bool,
  shutdown: CancellationToken,
  /// every upload task, so the stop waits for them
  tasks: TaskTracker,
  in_flight: Mutex<HashMap<Uuid, InFlight>>,
  queue: UploadQueue,
  governor: Arc<Governor>,
  /// the speed each running upload shows
  shown: Arc<ShownSpeeds>,
  /// how much was uploaded, counted as uploads succeed
  sent: Arc<SentTotals>,
  intake: Intake,
}

impl Uploads {
  /// The engine over `transfers.db`, whose succeeded uploads `sent` holds, uploading through
  /// `network`'s client, finding files in `shares` and users' groups in `users`, raising its
  /// events on `events`, pushing its records to `live`, counting in `telemetry` and getting
  /// relay agents' files from `relay`. It follows the options until `shutdown`; its tasks end
  /// when the client stops, and [`Uploads::stop`] cancels those still waiting.
  #[allow(
    clippy::too_many_arguments,
    reason = "the engine takes each part of the daemon it uses"
  )]
  pub fn new(
    db: Database,
    sent: SentTotals,
    config: Watcher<Options>,
    network: &Arc<Network>,
    users: Arc<Directory>,
    shares: Arc<Shares>,
    events: EventBus,
    live: Live,
    telemetry: Arc<Telemetry>,
    relay: Option<Arc<Controller>>,
    shutdown: CancellationToken,
  ) -> Arc<Self> {
    let options = config.current().values.clone();
    let grouped = users.clone();
    let uploads = Arc::new_cyclic(|this| Self {
      this: this.clone(),
      db,
      config,
      network: Arc::downgrade(network),
      users,
      shares,
      events,
      live,
      telemetry,
      relay,
      trusts_agents: options.flags.optimistic_relay_file_info,
      shutdown,
      tasks: TaskTracker::new(),
      in_flight: Mutex::new(HashMap::new()),
      queue: UploadQueue::new(
        &options,
        Box::new(move |username| grouped.queue_group(username)),
      ),
      governor: Arc::new(Governor::new(&options, network.speeds().upload())),
      shown: network.shown_speeds(),
      sent: Arc::new(sent),
      intake: Intake::default(),
    });
    let engine = Arc::downgrade(&uploads);
    // the engine is gone only at teardown, and its queue with it
    uploads.users.keep_queued(Box::new(move || {
      engine
        .upgrade()
        .map_or_else(Vec::new, |uploads| uploads.queue.users())
    }));
    tokio::spawn(
      uploads
        .clone()
        .follow_configuration()
        .instrument(info_span!("upload_groups")),
    );
    uploads
  }

  /// This engine, for its tasks to hold.
  fn this(&self) -> Arc<Self> {
    self
      .this
      .upgrade()
      .expect("the engine is alive while a method runs on it")
  }

  /// The Soulseek client; gone only once the daemon is torn down.
  fn client(&self) -> Result<Client, String> {
    self
      .network
      .upgrade()
      .map(|network| network.client().clone())
      .ok_or_else(|| SHUT_DOWN.to_string())
  }

  /// Where a new upload request queued in the group named `group` would land.
  pub fn forecast_in(&self, group: &str) -> Forecast {
    self.queue.forecast(group)
  }

  /// Where a new upload request from a user we know nothing about would land in the queue.
  pub fn default_forecast(&self) -> Forecast {
    self.queue.default_forecast()
  }

  /// The place a peer is told of the latest upload of `filename` to `username`, `None` when
  /// the queue holds none.
  pub fn place(&self, username: &str, filename: &str) -> Option<u32> {
    let place = self.queue.place(username, filename);
    debug!(username, filename, ?place, "place in the upload queue");
    place
  }

  /// How much was uploaded, in all and to each user.
  pub fn sent(&self) -> &Arc<SentTotals> {
    &self.sent
  }

  /// Takes every change of the options into the queue's groups and the speed limits.
  async fn follow_configuration(self: Arc<Self>) {
    let mut changes = self.config.changes();
    loop {
      let change = tokio::select! {
        () = self.shutdown.cancelled() => return,
        change = changes.recv() => change,
      };
      let current = match change {
        Ok(change) => change.current.clone(),
        Err(RecvError::Lagged(missed)) => {
          debug!(
            missed,
            "options changes missed; the upload groups follow the current ones"
          );
          self.config.current()
        }
        Err(RecvError::Closed) => return,
      };
      let options = &current.values;
      self.queue.configure(options);
      self.end_slotless();
      self.governor.configure(options);
    }
  }

  /// After a login: the users with uploads in the queue are watched, so their groups are
  /// current.
  pub async fn logged_in(&self) {
    let Ok(client) = self.client() else {
      return;
    };
    for username in self.queue.users() {
      self.users.watch_for_uploads(&client, &username).await;
    }
  }

  /// Writes the state, times, bytes, speed and error of `record`, adds its state to its
  /// history when it `entered` it, and pushes it. Whether it was removed is left as the
  /// listings have it. A failed write is logged; the upload goes on.
  async fn save(&self, record: &Record, entered: bool) {
    let written = record.clone();
    let sent = Arc::clone(&self.sent);
    let result = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        let write = store::save_state(&tx, &written)?;
        if let store::Saved::Refused(refused) = write {
          warn!(id = %written.id, %refused, "upload record not written");
        }
        if write == store::Saved::Written && entered {
          store::entered(&tx, written.id, written.state.kind(), chrono::Utc::now())?;
        }
        let saved = store::get(&tx, written.id)?;
        tx.commit()?;
        if write == store::Saved::Written {
          sent.completed(&written);
        }
        Ok(saved)
      })
      .await;
    match result {
      Ok(Some(saved)) if !saved.removed => self
        .live
        .publish(LiveFrame::TransfersUpdated(Box::new(saved.transfer()))),
      Ok(Some(_)) => {}
      Ok(None) => warn!(id = %record.id, "upload record gone; not written"),
      Err(e) => warn!(id = %record.id, error = %e, "upload record not written"),
    }
  }

  /// The upload `id` to `username`, removed or not; 404 when there is none.
  async fn record_of(&self, username: &str, id: Uuid) -> Result<Record, ServiceError> {
    reseek_transfer_records::listing::record(&self.db, TransferDirection::Upload, username, id)
      .await
      .map_err(ServiceError::internal)?
      .ok_or_else(|| not_found(username, id))
  }

  /// Cancels the upload `id` to `username`: a running one stops wherever it is and ends
  /// canceled; one that has not ended though no task runs it is ended canceled here. With
  /// `remove` it leaves the listings, once it has ended when it still runs, and so does one
  /// whose row cannot be read. 404 when there is no such upload.
  pub async fn cancel(&self, username: &str, id: Uuid, remove: bool) -> Result<(), ServiceError> {
    let direction = TransferDirection::Upload;
    let read = reseek_transfer_records::listing::record(&self.db, direction, username, id).await;
    let record = match read {
      Ok(Some(record)) => record,
      Ok(None) => return Err(not_found(username, id)),
      Err(DbError::Sqlite(e)) if remove && reseek_transfer_records::unreadable(&e) => {
        let removed = removal::remove_unreadable(&self.db, direction, username, id, &e)
          .await
          .map_err(ServiceError::internal)?;
        if removed.is_empty() {
          return Err(not_found(username, id));
        }
        removal::push(&self.live, direction, &removed);
        return Ok(());
      }
      Err(e) => return Err(ServiceError::internal(e)),
    };
    if self.cancel_running(id, remove, None) {
      return Ok(());
    }
    self.cancel_unrun(record, remove).await
  }

  /// Ends canceled the upload of `record`, which no task runs, unless it has ended, and with
  /// `remove` takes it out of the listings in the same write. A task keeps its upload's entry
  /// until it has written how it ended, so none can be writing this one.
  async fn cancel_unrun(&self, mut record: Record, remove: bool) -> Result<(), ServiceError> {
    let id = record.id;
    let canceled = TransferStates::Completed(TransferOutcome::Cancelled);
    let exception = reseek_core::wording::CANCELED.to_string();
    let unfinished = record
      .complete(TransferOutcome::Cancelled, Some(exception.clone()))
      .is_ok();
    if !unfinished && !remove {
      return Ok(());
    }
    let at = record.ended_at.unwrap_or_else(chrono::Utc::now);
    let (ended, removed) = self
      .db
      .write(move |conn| {
        let tx = conn.transaction()?;
        let ended = unfinished && store::end_unless_ended(&tx, id, canceled, at, &exception)?;
        if ended {
          store::entered(&tx, id, canceled, at)?;
        }
        let removed = if remove {
          removal::remove_one(&tx, TransferDirection::Upload, id)?
        } else {
          None
        };
        tx.commit()?;
        Ok((ended, removed))
      })
      .await
      .map_err(ServiceError::internal)?;
    if ended {
      info!(%id, username = record.username, "upload without a running task ended as canceled");
      self
        .live
        .publish(LiveFrame::TransfersUpdated(Box::new(record.transfer())));
    }
    if let Some(taken) = removed {
      removal::push(&self.live, TransferDirection::Upload, &[taken]);
    }
    Ok(())
  }

  /// Cancels every unfinished upload to `username`, each leaving the listings once it has ended
  /// as a cancel with removal does, then takes out the finished ones; for a user forgotten with
  /// their transfers. Returns how many it canceled or took out.
  pub async fn purge(&self, username: &str) -> Result<usize, ServiceError> {
    let direction = TransferDirection::Upload;
    let ids = reseek_transfer_records::listing::unfinished(&self.db, direction, username)
      .await
      .map_err(ServiceError::internal)?;
    let mut canceled = 0;
    for id in ids {
      match self.cancel(username, id, true).await {
        Ok(()) => canceled += 1,
        Err(e) => {
          let error = e.reason().unwrap_or(e.message());
          warn!(%id, username, error, "upload of a purged user not canceled");
        }
      }
    }
    let removed = removal::remove_finished_of(&self.db, direction, username)
      .await
      .map_err(ServiceError::internal)?;
    removal::push(&self.live, direction, &removed);
    info!(
      username,
      canceled,
      removed = removed.len(),
      "uploads of a forgotten user purged"
    );
    Ok(canceled + removed.len())
  }

  /// Stops the running upload `id`, marking it for removal with `remove` and noting `reason`;
  /// false when it is not running.
  fn cancel_running(&self, id: Uuid, remove: bool, reason: Option<&'static str>) -> bool {
    let mut in_flight = lock(&self.in_flight);
    let Some(entry) = in_flight.get_mut(&id) else {
      return false;
    };
    entry.remove |= remove;
    entry.reason = entry.reason.or(reason);
    entry.cancel.cancel();
    debug!(%id, remove, "running upload canceled");
    true
  }

  /// Puts the alternative speed limits in force for uploads, or the normal ones.
  pub fn switch_speed_limits(&self, alternative: bool) {
    self
      .governor
      .switch(alternative, &self.config.current().values);
  }

  /// Cancels every upload to `username` still waiting in the queue, ending each with
  /// "Blocked"; for a user just blocked from uploads.
  pub fn blocked(&self, username: &str) {
    self.cancel_waiting(username, BLOCKED);
  }

  /// Cancels the uploads waiting in a queue with no slots, which would never start: after a change
  /// of the options, and every minute for the users who moved into such a group since.
  pub fn end_slotless(&self) {
    for username in self.queue.users() {
      self.end_slotless_of(&username);
    }
  }

  /// Cancels the uploads waiting for `username` when the queue they wait in has no slots. A
  /// request in their name may be a stranger's, so it is asked of the user's own groups.
  fn end_slotless_of(&self, username: &str) {
    let options = self.config.current();
    let groups = &options.values.transfers.groups;
    if groups.has_no_slots(&self.users.queue_group(username)) {
      self.cancel_waiting(username, NO_SLOTS);
    }
  }

  /// Cancels every upload to `username` still waiting in the queue, ending each with `reason`.
  fn cancel_waiting(&self, username: &str, reason: &'static str) {
    let waiting = self.queue.waiting(username);
    let canceled = waiting
      .iter()
      .filter(|id| self.cancel_running(**id, false, Some(reason)))
      .count();
    if canceled > 0 {
      info!(username, canceled, reason, "queued uploads canceled");
    }
  }

  /// Every minute: drops the per-user turns of the intake that nobody holds or waits for.
  pub fn collect_idle_turns(&self) {
    self.intake.collect_idle();
  }

  /// Cancels, at shutdown and once the client is stopped, the uploads still waiting, so no peer
  /// is told of it, and waits for the upload tasks to end; what they leave unfinished the stop
  /// ends after.
  pub async fn stop(&self) {
    for entry in lock(&self.in_flight).values() {
      entry.cancel.cancel();
    }
    self.tasks.close();
    if tokio::time::timeout(STOPPING, self.tasks.wait())
      .await
      .is_err()
    {
      warn!(
        running = self.tasks.len(),
        "upload tasks still running at shutdown"
      );
    }
  }
}

#[cfg(test)]
mod tests {
  use std::sync::Arc;

  use api_types::state::UserStatistics;
  use api_types::transfers::TransferOutcome;
  use api_types::users::StatisticsSnapshot;
  use reseek_config::DEFAULT_GROUP;
  use reseek_transfer_records::sent::SentTotals;
  use reseek_transfer_records::state::State;
  use reseek_transfer_records::{Record, store};
  use tokio_util::sync::CancellationToken;
  use uuid::Uuid;

  use crate::harness;

  #[tokio::test]
  async fn a_waiting_leecher_stays_in_leechers_however_many_names_the_cache_takes() {
    let harness = harness::uploads("[transfers.groups.leechers.upload]\nslots = 1\n").await;
    let users = &harness.users;
    let reported = reseek_users::testing::reported(users);
    let shares_nothing = StatisticsSnapshot {
      statistics: UserStatistics {
        average_speed: 0,
        directory_count: 0,
        file_count: 0,
        upload_count: 0,
      },
      updated_at: chrono::Utc::now(),
    };
    reported.update("leecher", true, |facts| {
      facts.statistics = Some(shares_nothing);
    });
    assert_eq!(users.queue_group("leecher"), "leechers");
    harness
      .uploads
      .queue
      .enqueue(Uuid::new_v4(), "leecher", "Music\\Album\\01.mp3");
    // names a peer makes up, many times what the cache keeps
    for n in 0..30_000 {
      reported.update(&format!("fresh{n}"), true, |_| {});
    }
    assert!(reported.of("leecher").is_some(), "forgotten while queued");
    assert_eq!(users.queue_group("leecher"), "leechers");
  }

  #[tokio::test]
  async fn an_upload_is_counted_as_sent_once_when_its_success_is_written() {
    let harness = harness::uploads("").await;
    let uploads = &harness.uploads;
    let running = |bytes| {
      let mut record = Record::upload("alice", "Music\\Album\\01.mp3", 10);
      record.state = State::InProgress;
      record.bytes_transferred = bytes;
      record
    };
    let (mut delivered, mut failed) = (running(10), running(4));
    for record in [&delivered, &failed] {
      let record = record.clone();
      uploads
        .db
        .write(move |conn| store::insert(conn, &record))
        .await
        .unwrap();
    }
    uploads.save(&delivered, false).await;
    assert_eq!(uploads.sent().people(), 0, "still running");

    failed.state = State::Completed(TransferOutcome::Errored);
    uploads.save(&failed, true).await;
    delivered.state = State::Completed(TransferOutcome::Succeeded);
    uploads.save(&delivered, true).await;
    // the row has ended, so a second write is refused
    uploads.save(&delivered, true).await;
    let to_alice = uploads.sent().to("alice");
    assert_eq!((to_alice.files, to_alice.bytes), (1, 10));
    let read = SentTotals::read(&uploads.db).await.unwrap();
    assert_eq!(read.to("alice"), to_alice, "as the table has it");
  }

  #[tokio::test]
  async fn an_uploads_chunks_are_held_to_the_global_limit_as_well_as_its_groups() {
    let harness = harness::uploads("[transfers.upload]\nspeed_limit = 1\n").await;
    let pace = harness
      .uploads
      .governor
      .pace(Arc::new(|| DEFAULT_GROUP.to_string()));
    // the default group sets no limit, so 1 KiB/s is the global one: 102 bytes a 100 ms
    let granted = pace.chunk(50_000, &CancellationToken::new()).await;
    assert_eq!(granted, 102);
  }
}
