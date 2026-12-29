//! A directory of its own for the tests that boot no daemon, here and in the crates above: its
//! databases in memory unless a test brings its own, its configuration in a temporary directory,
//! and the shares, state and event stream it is handed, which a test hands on to the engine it
//! builds over the directory.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use std::sync::Arc;

use api_types::users::MessageCounts;
use cascade::Watcher;
use reseek_config::Options;
use reseek_config::paths::Paths;
use reseek_config::testing::{TempConfig, temp_config};
use reseek_core::events::{EventBus, EventLog};
use reseek_core::live::Live;
use reseek_core::state::StateOwner;
use reseek_shares::db::{Database, Location};
use reseek_shares::{Setup, Shares};
use tokio_util::sync::CancellationToken;

use crate::{Countries, Directory, MessagingReads, Parts};

/// An empty `users.db` in memory.
pub async fn users_db() -> Database {
  Database::memory(&crate::store::SCHEMA).await
}

/// A directory with the configuration a test gave it, and what it was handed.
pub struct Harness {
  /// the directory
  pub directory: Arc<Directory>,
  /// the `transfers.db` it reads the figures from
  pub transfers: Database,
  /// the events it raises
  pub events: EventBus,
  /// the shares it tells of what users see
  pub shares: Arc<Shares>,
  /// the daemon's state, which a test hands on to the engine it builds over it
  pub state: StateOwner,
  /// where it pushes summaries
  pub live: Live,
  /// its configuration, read again from `dir` on each reload
  pub config: Watcher<Options>,
  /// the directories of its configuration, which the shares keep theirs in
  pub paths: Paths,
  /// what stops its tasks, and those of whatever a test builds over it
  pub shutdown: CancellationToken,
  /// the directory holding `config.toml` and every directory of `paths`
  pub dir: tempfile::TempDir,
}

impl Harness {
  /// Writes `config` as `config.toml` and reloads it.
  pub async fn configure(&self, config: &str) {
    std::fs::write(self.dir.path().join("config.toml"), config).unwrap();
    self.config.reload().await.unwrap();
  }
}

/// No conversation and no messages with anyone: these tests keep no `messaging.db`.
fn no_messaging() -> MessagingReads {
  MessagingReads {
    conversation: Box::new(|_| Box::pin(async { Ok(None) })),
    figures: Box::new(|_| Box::pin(async { Ok((MessageCounts::default(), None)) })),
    times: Box::new(|_| Box::pin(async { Ok(Vec::new()) })),
  }
}

/// A directory whose `config.toml` holds `config`, with no Soulseek client attached and no
/// `messaging.db`: it finds no conversation and no messages with anyone.
pub async fn directory(config: &str) -> Harness {
  let transfers = reseek_transfer_records::fixtures::transfers().await;
  directory_with_transfers(temp_config(config), transfers).await
}

/// A directory on `config`, with no Soulseek client attached and no `messaging.db`, which reads
/// its figures from `transfers`: the database of the engine a test builds over it.
pub async fn directory_with_transfers(config: TempConfig, transfers: Database) -> Harness {
  open(config, transfers, no_messaging()).await
}

/// A directory whose `config.toml` holds `config`, with no Soulseek client attached, which
/// reads `messaging.db` with `messaging`, the reads of the engine a test builds over it.
pub async fn directory_reading(config: &str, messaging: MessagingReads) -> Harness {
  let transfers = reseek_transfer_records::fixtures::transfers().await;
  open(temp_config(config), transfers, messaging).await
}

async fn open(
  TempConfig { config, paths, dir }: TempConfig,
  transfers: Database,
  messaging: MessagingReads,
) -> Harness {
  let shutdown = CancellationToken::new();
  // as the daemon opens them when told not to scan at startup
  let setup = Setup {
    cache: paths.cache.clone(),
    backups: paths.backups.clone(),
    downloads: paths.downloads.clone(),
    scan_at_startup: false,
    force_scan: false,
    volatile: false,
    case_sensitive: false,
    rescan_on_schedule: false,
    browse_caches: true,
    scans: Box::new(|_| Box::pin(async {})),
    publish: Box::new(|_| {}),
  };
  let shares = Shares::open(&config, |o: &Options| &o.shares, setup, shutdown.clone())
    .await
    .unwrap();
  let events = EventBus::new();
  let live = Live::new(shutdown.clone());
  let state = StateOwner::new(&config.current(), &paths, live.clone());
  let parts = Parts {
    transfers: transfers.clone(),
    messaging,
    event_log: EventLog::open(&Location::memory(), &events).await.unwrap(),
    config: config.clone(),
    live: live.clone(),
    events: events.clone(),
    shares: shares.clone(),
    countries: Countries::open(config.clone(), &paths.data).await.unwrap(),
  };
  let directory = Directory::open(&Location::memory(), parts, shutdown.clone())
    .await
    .unwrap();
  Harness {
    directory,
    transfers,
    events,
    shares,
    state,
    live,
    config,
    paths,
    shutdown,
    dir,
  }
}
