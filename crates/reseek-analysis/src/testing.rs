//! What the daemon's tests reach in the analysis service that the API does not give them.

use std::sync::Arc;

use reseek_files::FileTarget;
use reseek_shares::lock;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::Analysis;
use crate::jobs::Running;

impl Analysis {
  /// Takes a worker with `target`, a file of no job, and returns the part it runs as. A test with
  /// one worker holds it so the files it queues wait until [`Analysis::release_worker`], which no
  /// real analysis does for long enough to count on.
  pub async fn hold_worker(&self, target: &FileTarget) -> Uuid {
    let part = Uuid::new_v4();
    let running = Running {
      part,
      job: Uuid::new_v4(),
      file: self
        .files
        .local_file(target)
        .await
        .expect("the file a test holds the worker with is under a root"),
      queued_at: chrono::Utc::now(),
      started_at: chrono::Utc::now(),
      cancel: CancellationToken::new(),
      progress: Arc::default(),
    };
    lock(&self.running).push(running);
    part
  }

  /// Frees the worker [`Analysis::hold_worker`] took as `part`, so the files waiting start.
  pub fn release_worker(&self, part: Uuid) {
    lock(&self.running).retain(|running| running.part != part);
    self.wake.notify_one();
  }
}
