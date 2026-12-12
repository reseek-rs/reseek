//! What the daemon's tests reach in the download engine that the API does not give them.

use std::time::Duration;

use reseek_shares::lock;
use tokio::sync::{MutexGuard, watch};
use tokio::time::Instant;
use uuid::Uuid;

use crate::Downloads;
pub use crate::away::Heard;

/// How long a file the peer took into its queue holds the slot it asked in. A test times the
/// end of a silent peer's window against it.
pub const SETTLED_AFTER: Duration = crate::attempt::SETTLED_AFTER;

impl Downloads {
  /// Whether the engine keeps the download `id`'s cancel handle, from the moment its record is
  /// written until its task has written how it ended. A test waits for a task to let go of a
  /// download, which its record does not tell: the task writes the record before it lets go.
  pub fn is_running(&self, id: Uuid) -> bool {
    lock(&self.in_flight).contains_key(&id)
  }

  /// Holds the move of every arrived file until the guard is dropped. A test pauses, cancels or
  /// stops a download in the middle of its move, which no real move lasts long enough for.
  pub async fn hold_moves(&self) -> MutexGuard<'_, ()> {
    self.move_gate.lock().await
  }

  /// How many arrived files are being moved. A test sees a move waiting at the gate of
  /// [`Downloads::hold_moves`], which neither the record nor the API shows.
  pub fn moving_files(&self) -> usize {
    self.moving.len()
  }

  /// Follows the word on `username` as their downloads hear it. A test sees a status the server
  /// sent, or a login, reach the downloads, which no record shows while none waits on them.
  pub fn follow(&self, username: &str) -> watch::Receiver<Heard> {
    self.away.follow(username)
  }

  /// The last word on `username`, as [`Downloads::follow`] gives it.
  pub fn heard(&self, username: &str) -> Heard {
    self.away.now(username)
  }

  /// Takes word that `username` left a file's place question asked at `asked` unanswered for
  /// its whole window; true when they became silent. A test marks a peer silent without
  /// waiting out a real window.
  pub fn mark_silent(&self, username: &str, asked: Instant) -> bool {
    self.away.went_silent(username, asked)
  }

  /// Asks the server whether `username` is offline now, as a waiting download does. A test
  /// holds the check between the server's answer and its end, which only a direct call can.
  pub async fn ask_offline(&self, username: &str) -> Option<bool> {
    self.status_offline(username).await
  }

  /// Asks the server to tell of `username`'s status, as a download's first try does. A test
  /// checks that a user both downloaded from and watched for uploads stays watched, without a
  /// peer to download from.
  pub fn watch(&self, username: &str) {
    self.watch_user(username);
  }

  /// Whether no download a stop interrupted waits to be resumed any more. A test waits for the
  /// resume a login starts, which leaves nothing in the records when it has nothing to enqueue.
  pub async fn resumed(&self) -> bool {
    *self.resuming.lock().await
  }
}
