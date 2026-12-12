//! An engine of its own for the unit tests: `search.db` in memory over the directory the users
//! crate gives tests, and a client that never connects.

use std::sync::Arc;

use reseek_core::live::Live;
use reseek_core::state::StateOwner;
use reseek_network::Network;
use reseek_shares::db::Location;
use reseek_users::testing::harness;
use reseek_users::{Directory, Users};
use soulseek_client::Handler;

use crate::Searches;

/// Answers no peer: these tests never connect.
struct NoAnswers;

impl Handler for NoAnswers {}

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
  let harness::Harness {
    directory: users,
    shares,
    state,
    live,
    config,
    shutdown,
    dir,
    ..
  } = harness::directory("").await;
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
