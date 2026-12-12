//! An engine of its own for the unit tests: `search.db` and the directory's databases in memory,
//! a client that never connects, and the configuration in a temporary directory.

use std::sync::Arc;

use api_types::messaging::conversations::ConversationSummary;
use api_types::users::MessageCounts;
use cascade::Watcher;
use chrono::{DateTime, Utc};
use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::Defaults;
use reseek_core::live::Live;
use reseek_core::state::StateOwner;
use reseek_network::Network;
use reseek_shares::db::{Database, Location};
use reseek_shares::{Setup, Shares};
use reseek_users::{Directory, Parts, Users};
use rusqlite::Connection;
use soulseek_client::Handler;
use tokio_util::sync::CancellationToken;

use crate::Searches;

/// Answers no peer: these tests never connect.
struct NoAnswers;

impl Handler for NoAnswers {}

/// No conversation with anyone: these tests keep no `messaging.db`.
fn no_conversation(_: &Connection, _: &str) -> rusqlite::Result<Option<ConversationSummary>> {
  Ok(None)
}

/// No messages with anyone.
fn no_messages(
  _: &Connection,
  _: &str,
) -> rusqlite::Result<(MessageCounts, Option<DateTime<Utc>>)> {
  Ok((MessageCounts::default(), None))
}

/// The engine and what it was handed.
pub struct Harness {
  /// the engine
  pub searches: Arc<Searches>,
  /// the directory it finds countries and buddies in
  pub users: Arc<Directory>,
  /// the users service over `users`, which writes a user's notes and buddy as the API does
  pub service: Users,
  /// the daemon's state, which holds the rooms we are in
  pub state: StateOwner,
  /// where it pushes searches and responses
  pub live: Live,
  /// the directory holding `config.toml` and the shares' directories
  _dir: tempfile::TempDir,
}

/// An engine on the default configuration, whose client is not connected.
pub async fn searches() -> Harness {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), "").unwrap();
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
  let shares = Shares::open(
    &config,
    |o: &reseek_config::Options| &o.shares,
    setup,
    shutdown.clone(),
  )
  .await
  .unwrap();
  let state = reseek_core::testing::state();
  let live = Live::new(shutdown.clone());
  let parts = Parts {
    transfers: reseek_transfer_records::fixtures::transfers().await,
    // the stand-in reads never look at it
    messaging: Database::memory(&reseek_users::SCHEMA).await,
    conversation_summary: no_conversation,
    message_figures: no_messages,
    config: config.clone(),
    state: state.clone(),
    live: live.clone(),
    events: reseek_core::events::EventBus::new(),
    shares: shares.clone(),
  };
  let users = Directory::open(&Location::memory(), parts, shutdown.clone())
    .await
    .unwrap();
  let network = Network::new(&config, NoAnswers, shares, state.clone(), shutdown).unwrap();
  users.attach_client(network.client().clone());
  let service = Users::new(
    users.clone(),
    network.client().clone(),
    // no test here removes a user
    Box::new(|_| Box::pin(async { Ok(()) })),
    config.clone(),
    live.clone(),
  );
  let searches = Searches::open(
    &Location::memory(),
    network,
    users.clone(),
    state.clone(),
    live.clone(),
    config,
  )
  .await
  .unwrap();
  Harness {
    searches,
    users,
    service,
    state,
    live,
    _dir: dir,
  }
}
