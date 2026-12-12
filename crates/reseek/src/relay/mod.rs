//! Relay mode: one daemon on the network, the controller, serves the shares of others, its
//! agents, under its own login. An agent, the `reseek-agent` program, dials the controller's
//! socket, proves it holds its secret, uploads its share index, and sends the bytes of its files
//! over HTTP when a peer downloads one through the controller; it may also fetch the
//! controller's finished downloads.
//!
//! [`Relay`] holds the [`Controller`] when relay mode is on.

mod controller;
mod service;

use std::sync::Arc;

use cascade::Watcher;
use tokio_util::sync::CancellationToken;

pub use controller::{
  AgentSocket, CloseFrame, Controller, Form, FormError, Frame, Part, Piece, RelayStream,
  SocketError,
};

use crate::config::Options;
use crate::events::EventBus;
use crate::paths::Paths;
use crate::state::StateOwner;
use crate::telemetry::Telemetry;
use reseek_shares::Shares;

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

#[cfg(test)]
mod tests {
  use std::path::{Path, PathBuf};

  use crate::testing::{app, load_agent_host};

  const CONTROLLER: &str = "[relay]\nenabled = true\nmode = \"controller\"\n\
    [relay.agents.nas]\ninstance_name = \"nas\"\nsecret = \"nas-secret-0123456789\"\n";

  /// The files under `dir` that hold the index of the agent `nas`.
  fn kept_indexes(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
      let path = entry.unwrap().path();
      if path.is_dir() {
        found.extend(kept_indexes(&path));
      } else if path
        .file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with("shares.nas."))
      {
        found.push(path);
      }
    }
    found
  }

  #[tokio::test]
  async fn a_start_without_relay_mode_deletes_the_kept_agent_indexes() {
    let controller = app(CONTROLLER, &[]).await;
    load_agent_host(&controller.state.shares, "nas", "Music").await;
    assert!(controller.state.shares.remove_host("nas"));
    assert!(!kept_indexes(controller.dir.path()).is_empty());

    let off = CONTROLLER.replace("enabled = true", "enabled = false");
    std::fs::write(controller.dir.path().join("config.toml"), off).unwrap();
    let plain = controller.restarted(&[]).await;
    assert!(plain.state.shares.away_hosts().is_empty());
    assert_eq!(kept_indexes(plain.dir.path()), Vec::<PathBuf>::new());
  }
}
