//! An engine of its own for the unit tests: `messaging.db` in memory, read by the directory the
//! users crate gives tests, and a Soulseek client that never connects.

use std::sync::Arc;

use reseek_core::state::StateOwner;
use reseek_network::Network;
use reseek_shares::db::Database;
use reseek_users::testing::harness;
use reseek_users::{Directory, Users};
use soulseek_client::Handler;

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
  let db = Database::memory(&SCHEMA).await;
  let harness::Harness {
    directory,
    events,
    shares,
    state,
    live,
    config,
    shutdown,
    dir,
    ..
  } = harness::directory_reading(config, db.clone(), conversation_summary, message_figures).await;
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
