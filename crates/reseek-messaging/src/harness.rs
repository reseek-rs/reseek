//! An engine of its own for the unit tests: `messaging.db` in memory, read by the directory the
//! users crate gives tests, and a Soulseek client that never connects.

use std::sync::Arc;

use reseek_core::state::StateOwner;
use reseek_shares::db::Database;
use reseek_users::testing::harness;
use reseek_users::{MessageFiguresRead, Users};

use crate::{Messaging, SCHEMA, conversation_summary, message_figures};

/// The engine, with the users it asks and the state it keeps.
pub struct Harness {
  /// the engine
  pub messaging: Arc<Messaging>,
  /// the API's user calls, over the same directory the engine touches
  pub users: Users,
  /// the state document, which holds our status and the rooms we are in
  pub state: StateOwner,
  /// the directory holding `config.toml` and the shares' caches, removed with the harness
  _dir: tempfile::TempDir,
}

/// The engine whose `config.toml` holds `config`, logged out, as the daemon builds it.
pub async fn messaging(config: &str) -> Harness {
  messaging_reading(config, Database::memory(&SCHEMA).await, message_figures).await
}

/// [`messaging`] over the `messaging.db` given, whose message figures the directory reads with
/// `figures`.
pub async fn messaging_reading(config: &str, db: Database, figures: MessageFiguresRead) -> Harness {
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
  } = harness::directory_reading(config, db.clone(), conversation_summary, figures).await;
  let network =
    reseek_network::testing::unconnected(&config, shares, state.clone(), shutdown.clone());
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
    state,
    _dir: dir,
  }
}
