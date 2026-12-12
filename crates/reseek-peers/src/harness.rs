//! Answers of their own for the unit tests: over the directory the users crate gives tests, on
//! a client that never connects, with no transfer engine attached.

use std::sync::Arc;

use reseek_core::activity::Activity;
use reseek_network::Network;
use reseek_telemetry::Telemetry;
use reseek_users::testing::harness;
use soulseek_client::Handler;

use crate::{Edges, IncomingSearches};

/// Answers no peer: these tests never connect.
struct NoAnswers;

impl Handler for NoAnswers {}

/// The answers and what they were handed.
pub struct Harness {
  /// the answers
  pub edges: Arc<Edges>,
  /// the network the answers hold only weakly
  _network: Arc<Network>,
  /// the directory holding `config.toml` and the shares' directories
  _dir: tempfile::TempDir,
}

impl Harness {
  /// Every metric as the exposition writes it.
  pub fn exposed(&self) -> String {
    let metrics = self.edges.telemetry.metrics();
    reseek_telemetry::registry::text(&metrics.registry.families())
  }
}

/// The answers on the configuration `config`, going out on a client that is not connected.
pub async fn edges(config: &str) -> Harness {
  let harness::Harness {
    directory: users,
    transfers,
    shares,
    state,
    live,
    config,
    shutdown,
    dir,
    ..
  } = harness::directory(config).await;
  let network = Network::new(
    &config,
    NoAnswers,
    shares.clone(),
    state.clone(),
    shutdown.clone(),
  )
  .unwrap();
  users.attach_client(network.client().clone());
  let searches = IncomingSearches::new(&config.current().values, shutdown.clone());
  let edges = Arc::new(Edges::new(
    users,
    Activity::new(live),
    shares,
    config,
    Telemetry::new(transfers, shutdown),
    state,
    searches,
  ));
  // the network alone: no request here queues an upload or takes a file, which the engines do
  assert!(edges.network.set(Arc::downgrade(&network)).is_ok());
  Harness {
    edges,
    _network: network,
    _dir: dir,
  }
}
