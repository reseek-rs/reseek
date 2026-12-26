//! What the daemon's tests reach in the search engine that the API does not give them.

use std::time::Duration;

use api_types::search::{Search, SearchResponse};
use rusqlite::Connection;
use tokio::sync::OwnedSemaphorePermit;
use uuid::Uuid;

use crate::{Searches, store};

/// How long canceling or deleting a running search waits for it to end. A test that cancels a
/// search waiting for a slot checks the cancel came back sooner.
pub const ENDING: Duration = crate::ENDING;

impl Searches {
  /// Whether the search `id` is handed to its task. A test drops the request that started a
  /// search at that moment, which the database cannot tell, as the row is written before.
  pub fn is_running(&self, id: Uuid) -> bool {
    self.running().contains_key(&id)
  }

  /// Takes one of the slots searches run in. A test holds it so a search waits for a slot that
  /// no end of a session frees, which no search the server keeps running can do.
  pub async fn hold_slot(&self) -> OwnedSemaphorePermit {
    self
      .slots
      .clone()
      .acquire_owned()
      .await
      .expect("the slots are never closed")
  }
}

/// Writes `search`, which ended, with the `responses` it took into a `search.db` no engine has
/// open, as the search leaves them when it ends here; false when a search has its id already.
/// The seeder of an application directory for performance runs (`examples/seed.rs` of `reseek`)
/// fills the search history with it.
pub fn write_finished(
  conn: &mut Connection,
  search: &Search,
  responses: &[SearchResponse],
) -> rusqlite::Result<bool> {
  let stored = store::compressed(responses)?;
  Ok(store::insert(conn, search)? && store::finish(conn, search, &stored)?)
}
