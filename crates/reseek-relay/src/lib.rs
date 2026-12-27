//! Relay mode: one daemon on the network, the controller, serves the shares of others, its
//! agents, under its own login. An agent, the `reseek-agent` program, dials the controller's
//! socket, proves it holds its secret, uploads its share index, and sends the bytes of its files
//! over HTTP when a peer downloads one through the controller; it may also fetch the
//! controller's finished downloads.
//!
//! [`Relay`] holds the [`Controller`] when relay mode is on.

#![warn(missing_docs)]

mod controller;
mod service;
#[cfg(any(test, feature = "testing"))]
pub mod testing;

use std::sync::Arc;

use cascade::Watcher;
use tokio_util::sync::CancellationToken;

pub use controller::{
  AgentSocket, CloseFrame, Controller, Form, FormError, Frame, Part, Piece, RelayStream,
  SocketError,
};
pub use service::{AgentCredential, RelayService, disabled};

use reseek_config::Options;
use reseek_config::paths::Paths;
use reseek_core::events::EventBus;
use reseek_core::state::StateOwner;
use reseek_shares::Shares;
use reseek_telemetry::Telemetry;

/// The relay as this daemon started it.
pub struct Relay {
  /// the controller, when relay mode is on
  pub controller: Option<Arc<Controller>>,
}

impl Relay {
  /// The controller when the options the daemon started with turn relay mode on; with it off,
  /// the indexes an earlier run kept for its agents are deleted, as no agent is configured.
  pub fn new(
    config: &Watcher<Options>,
    shares: &Arc<Shares>,
    events: &EventBus,
    state: &StateOwner,
    telemetry: &Arc<Telemetry>,
    paths: &Paths,
    shutdown: &CancellationToken,
  ) -> Arc<Self> {
    let enabled = config.current().values.relay.enabled;
    if !enabled {
      for name in shares.away_hosts() {
        shares.forget_away(&name);
      }
    }
    let controller = enabled.then(|| {
      Controller::new(
        config.clone(),
        shares.clone(),
        events.clone(),
        state.clone(),
        telemetry.clone(),
        paths.downloads.clone(),
        shutdown.clone(),
      )
    });
    Arc::new(Self { controller })
  }
}
