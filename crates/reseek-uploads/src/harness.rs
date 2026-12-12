//! An engine of its own for the unit tests: over the directory the users crate gives tests, with
//! a client that never connects.

use std::sync::Arc;

use reseek_network::Network;
use reseek_telemetry::Telemetry;
use reseek_users::Directory;
use reseek_users::testing::harness;
use soulseek_client::Handler;

use crate::Uploads;

/// Answers no peer: these tests never connect.
struct NoAnswers;

impl Handler for NoAnswers {}

/// The engine and what it was handed.
pub struct Harness {
  /// the engine
  pub uploads: Arc<Uploads>,
  /// the directory it finds users' groups in
  pub users: Arc<Directory>,
  /// the network the engine holds only weakly
  _network: Arc<Network>,
  /// the directory holding `config.toml` and the shares' directories
  _dir: tempfile::TempDir,
}

/// An engine on the configuration `config`, whose client is not connected.
pub async fn uploads(config: &str) -> Harness {
  let harness::Harness {
    directory: users,
    transfers,
    events,
    shares,
    state,
    live,
    config,
    shutdown,
    dir,
    ..
  } = harness::directory(config).await;
  let network = Network::new(&config, NoAnswers, shares.clone(), state, shutdown.clone()).unwrap();
  users.attach_client(network.client().clone());
  let telemetry = Telemetry::new(transfers.clone(), shutdown.clone());
  let uploads = Uploads::new(
    transfers,
    config,
    &network,
    users.clone(),
    shares,
    events,
    live,
    telemetry,
    None,
    shutdown,
  );
  Harness {
    uploads,
    users,
    _network: network,
    _dir: dir,
  }
}
