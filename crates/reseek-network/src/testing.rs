//! A network for the tests of the engines above that boot no daemon and never connect.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use std::sync::Arc;

use cascade::Watcher;
use reseek_config::Options;
use reseek_core::state::StateOwner;
use reseek_shares::Shares;
use soulseek_client::handler::Handler;
use tokio_util::sync::CancellationToken;

use crate::Network;

/// Answers no peer: a network made here never connects.
struct NoAnswers;

impl Handler for NoAnswers {}

/// A network on `config` whose client is disconnected and stays so, as [`Network::new`] makes it
/// from what a test hands its engine.
pub fn unconnected(
  config: &Watcher<Options>,
  shares: Arc<Shares>,
  state: StateOwner,
  shutdown: CancellationToken,
) -> Arc<Network> {
  Network::new(config, NoAnswers, &shares, state, shutdown).unwrap()
}
