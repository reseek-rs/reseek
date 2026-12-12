//! What the tests of more than one domain ask of the daemon's answers to peers.

use std::net::SocketAddr;
use std::sync::Arc;

use reseek::peers::Edges;
use reseek::testing::TestApp;

/// The peer at `ip`, on the port Soulseek clients listen on.
pub fn from(ip: &str) -> SocketAddr {
  format!("{ip}:2234").parse().unwrap()
}

/// The answers to peers of the daemon `app`.
pub fn edges(app: &TestApp) -> Arc<Edges> {
  app.state.peers.clone()
}

/// Every metric of `app` as the exposition writes it.
pub fn exposed(app: &TestApp) -> String {
  let metrics = app.state.telemetry.metrics();
  reseek::telemetry::registry::text(&metrics.registry.families())
}
