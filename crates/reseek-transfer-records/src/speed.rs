//! Which pair of speed limits is in force, the normal or the alternative one: kept in
//! `transfers.db` so it lasts across restarts, shown in the state document, and in force for the
//! global limits of each direction and the uploads' privileged bucket.

use std::sync::Arc;

use reseek_config::Options;
use reseek_shares::db::{Database, DbError};
use rusqlite::{Connection, OptionalExtension};
use soulseek_client::transfer::{Chunk, Transfer};
use tokio_util::sync::CancellationToken;
use tracing::debug;

use super::bucket::TokenBucket;

/// The global upload and download speed limits: one bucket per direction, which every transfer
/// going that way asks after its own limits.
pub struct Global {
  upload: Arc<TokenBucket>,
  download: Arc<TokenBucket>,
}

/// The upload and download limits `options` set for the pair `alternative` names.
fn pair(options: &Options, alternative: bool) -> (Option<u32>, Option<u32>) {
  let transfers = &options.transfers;
  (
    transfers.upload_speed_limit(alternative),
    transfers.download_speed_limit(alternative),
  )
}

impl Global {
  /// The limits `options` set for the pair `alternative` names, each bucket full.
  pub fn new(options: &Options, alternative: bool) -> Self {
    let (upload, download) = pair(options, alternative);
    // the bucket takes 0 as no limit
    let bucket = |limit: Option<u32>| Arc::new(TokenBucket::for_speed(limit.unwrap_or(0)));
    Self {
      upload: bucket(upload),
      download: bucket(download),
    }
  }

  /// Puts the limits `options` set for the pair `alternative` names in force from the buckets'
  /// next 100 ms on.
  pub fn set(&self, options: &Options, alternative: bool) {
    let (upload, download) = pair(options, alternative);
    self.upload.set_speed(upload.unwrap_or(0));
    self.download.set_speed(download.unwrap_or(0));
    debug!(?upload, ?download, "global speed limits set");
  }

  /// The bucket every upload asks after its group's.
  pub fn upload(&self) -> Arc<TokenBucket> {
    self.upload.clone()
  }

  /// The pace of one download, held to the download bucket.
  pub fn download_pace(&self) -> DownloadPace {
    DownloadPace(self.download.clone())
  }
}

/// The bytes a chunk may move, once some may.
pub type Granted = std::pin::Pin<Box<dyn std::future::Future<Output = u32> + Send>>;

/// The pace of one download: each chunk asks the download bucket, and what it granted and the
/// chunk did not move goes back to it.
pub struct DownloadPace(Arc<TokenBucket>);

impl DownloadPace {
  /// How many of the `want` bytes the next chunk may move, waiting until some may.
  async fn chunk(&self, want: u32, cancel: &CancellationToken) -> u32 {
    // the client sees the cancel and ends the download
    self.0.get(want, cancel).await.unwrap_or(0)
  }

  /// A chunk was granted `granted` bytes and moved `moved` of them.
  fn report(&self, granted: u32, moved: u32) {
    self.0.give_back(granted.saturating_sub(moved));
  }

  /// The governor and the reporter the client calls at each chunk.
  pub fn callbacks(
    self,
  ) -> (
    impl Fn(&Transfer, u32) -> Granted + Send + Sync + 'static,
    impl Fn(&Transfer, Chunk) + Send + Sync + 'static,
  ) {
    let pace = Arc::new(self);
    let reporting = pace.clone();
    let governor = move |_: &Transfer, want| -> Granted {
      let pace = pace.clone();
      // the client drops the wait when it ends the download
      Box::pin(async move { pace.chunk(want, &CancellationToken::new()).await })
    };
    let reporter = move |_: &Transfer, chunk: Chunk| reporting.report(chunk.allowed, chunk.moved);
    (governor, reporter)
  }
}

fn read(conn: &Connection) -> rusqlite::Result<bool> {
  let stored = conn
    .query_row(
      "SELECT alternative FROM speed_limits WHERE id = 1",
      [],
      |row| row.get(0),
    )
    .optional()?;
  // there is no row until the first switch, and until then the normal limits are in force
  Ok(stored.unwrap_or(false))
}

fn write(conn: &Connection, alternative: bool) -> rusqlite::Result<()> {
  conn.execute(
    "INSERT INTO speed_limits (id, alternative) VALUES (1, ?1) \
     ON CONFLICT (id) DO UPDATE SET alternative = excluded.alternative",
    [alternative],
  )?;
  Ok(())
}

/// Whether the alternative speed limits were in force when last switched.
pub async fn stored(db: &Database) -> Result<bool, DbError> {
  db.read(read).await
}

/// Keeps whether the alternative speed limits are in force, for the next start.
pub async fn keep(db: &Database, alternative: bool) -> Result<(), DbError> {
  db.write(move |conn| write(conn, alternative)).await
}

#[cfg(test)]
mod tests {
  #[tokio::test(start_paused = true)]
  async fn a_download_takes_what_the_global_limit_grants_and_gives_back_what_it_did_not_move() {
    use tokio::time::Instant;
    use tokio_util::sync::CancellationToken;

    let options: reseek_config::Options =
      toml::from_str("[transfers.download]\nspeed_limit = 1\n").unwrap();
    let pace = super::Global::new(&options, false).download_pace();
    let never = CancellationToken::new();
    let before = Instant::now();
    assert_eq!(pace.chunk(1000, &never).await, 102, "1 KiB/s");
    // 50 of them read
    pace.report(102, 50);
    assert_eq!(pace.chunk(1000, &never).await, 52, "what came back");
    assert_eq!(Instant::now(), before);
    pace.report(52, 52);
    assert_eq!(pace.chunk(1000, &never).await, 102);
    assert_eq!(
      Instant::now() - before,
      std::time::Duration::from_millis(100)
    );
  }
}
