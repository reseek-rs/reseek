//! An engine of its own for the unit tests: `messaging.db` and `users.db` in memory, the
//! configuration in a temporary directory, and a Soulseek client that never connects.

use std::sync::Arc;

use cascade::Watcher;
use reseek_config::Options;
use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::Defaults;
use reseek_core::events::EventBus;
use reseek_core::live::Live;
use reseek_core::state::StateOwner;
use reseek_network::Network;
use reseek_shares::db::{Database, Location};
use reseek_shares::{Setup, Shares};
use reseek_users::{Directory, Parts, Users};
use soulseek_client::Handler;
use tokio_util::sync::CancellationToken;

use crate::{Messaging, SCHEMA, conversation_summary, message_figures};

/// The engine, with the users it asks and the state it keeps.
pub struct Harness {
  /// the engine
  pub messaging: Arc<Messaging>,
  /// the API's user calls, over the same directory the engine touches
  pub users: Users,
  /// the directory the engine touches
  pub directory: Arc<Directory>,
  /// the state document, which holds our status and the rooms we are in
  pub state: StateOwner,
  /// the directory holding `config.toml` and the shares' caches, removed with the harness
  _dir: tempfile::TempDir,
}

/// A client that answers no peer: these tests never connect.
struct NoPeers;

impl Handler for NoPeers {}

/// The engine whose `config.toml` holds `config`, logged out, as the daemon builds it.
pub async fn messaging(config: &str) -> Harness {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), config).unwrap();
  let sources = Sources {
    env: Vec::new(),
    files: ConfigFiles::new(&[], dir.path()).unwrap(),
    cli: Vec::new(),
  };
  let config = Watcher::new(load::layers(
    &sources,
    &Defaults::new(Some(dir.path())),
    None,
  ))
  .unwrap();
  let shutdown = CancellationToken::new();
  let path = |name: &str| {
    let path = dir.path().join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
  };
  // as the daemon opens them when told not to scan at startup
  let setup = Setup {
    cache: path("cache"),
    backups: path("backups"),
    downloads: path("downloads"),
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
  let db = Database::memory(&SCHEMA).await;
  let state = reseek_core::testing::state();
  let live = Live::new(shutdown.clone());
  let events = EventBus::new();
  let parts = Parts {
    transfers: reseek_transfer_records::fixtures::transfers().await,
    messaging: db.clone(),
    conversation_summary,
    message_figures,
    config: config.clone(),
    state: state.clone(),
    live: live.clone(),
    events: events.clone(),
    shares: shares.clone(),
  };
  let directory = Directory::open(&Location::memory(), parts, shutdown.clone())
    .await
    .unwrap();
  let network = Network::new(&config, NoPeers, shares, state.clone(), shutdown.clone()).unwrap();
  directory.attach_client(network.client().clone());
  let messaging = Messaging::open(
    db,
    network.clone(),
    directory.clone(),
    live.clone(),
    events,
    config.clone(),
    state.clone(),
    shutdown,
  )
  .await
  .unwrap();
  let purging = messaging.clone();
  let users = Users::new(
    directory.clone(),
    network.client().clone(),
    Box::new(move |username| {
      let messaging = purging.clone();
      Box::pin(async move { messaging.purge(&username).await })
    }),
    config,
    live,
  );
  Harness {
    messaging,
    users,
    directory,
    state,
    _dir: dir,
  }
}
