//! What the daemon's tests reach in the upload engine that the answers to peers and the API do
//! not give them: the queue without a task behind it, the uploads in flight, the addresses the
//! queue's bounds count and the intake's backlog.

use std::net::IpAddr;
use std::sync::atomic::Ordering;

use reseek_shares::lock;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{InFlight, Uploads};

/// How many users may have uploads in the queue at once. A test fills the queue to it.
pub const QUEUED_USERS: usize = crate::intake::QUEUED_USERS;

/// How many of the users in the queue may have asked from one address. A test fills an address's
/// share to it.
pub const QUEUED_PER_ADDRESS: usize = crate::intake::QUEUED_PER_ADDRESS;

impl Uploads {
  /// Puts the upload `id` of `filename` to `username` in the queue, with no task or record behind
  /// it. A test holds a place in the queue this way that no upload running can take from it.
  pub fn queue_upload(&self, id: Uuid, username: &str, filename: &str) {
    self.queue.enqueue(id, username, filename);
  }

  /// Takes the upload `id` out of the queue as its task does when it ends.
  pub fn leave_queue(&self, id: Uuid) {
    self.queue.complete(id);
  }

  /// The users with uploads in the queue. A test waits for the queue to let go of them, which
  /// happens after their records have ended.
  pub fn queued_users(&self) -> Vec<String> {
    self.queue.users()
  }

  /// Counts `username` against the address `from` in the queue's bounds, as a request of theirs
  /// queued from there does.
  pub fn counted_from(&self, username: &str, from: IpAddr) {
    self.queued_from(username, from);
  }

  /// Makes `waiting` requests wait to be decided at a pace of `pace_millis` each. A test brings
  /// the intake to the backlog no peer could build without thousands of requests.
  pub fn set_backlog(&self, waiting: usize, pace_millis: f64) {
    self.intake.waiting.store(waiting, Ordering::Release);
    self
      .intake
      .latency
      .store(pace_millis.to_bits(), Ordering::Release);
  }

  /// Keeps `cancel` for the upload `id`, as its task does from the moment its record is written,
  /// and notes whether its user `asked` for it. A test stands in for a task this way that would
  /// otherwise end the upload at once, the daemon not being connected.
  pub fn in_flight(&self, id: Uuid, cancel: CancellationToken, asked: bool) {
    let entry = InFlight {
      cancel,
      remove: false,
      reason: None,
      ended: false,
      asked,
      gone: false,
    };
    lock(&self.in_flight).insert(id, entry);
  }

  /// Marks the client's upload `id`, which is in flight, ended before its task has written how.
  pub fn client_ended(&self, id: Uuid) {
    lock(&self.in_flight)
      .get_mut(&id)
      .expect("the upload is in flight")
      .ended = true;
  }

  /// Whether the user of the upload `id`, which is in flight, asked for it.
  pub fn was_asked(&self, id: Uuid) -> bool {
    lock(&self.in_flight)
      .get(&id)
      .expect("the upload is in flight")
      .asked
  }

  /// Why the upload `id`, which is in flight, was canceled, when not by a plain cancel.
  pub fn cancel_reason(&self, id: Uuid) -> Option<&'static str> {
    lock(&self.in_flight)
      .get(&id)
      .expect("the upload is in flight")
      .reason
  }

  /// How many uploads are in flight. A test waits for their tasks to have written how they ended.
  pub fn in_flight_count(&self) -> usize {
    lock(&self.in_flight).len()
  }
}
