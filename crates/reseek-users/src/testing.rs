//! What the daemon's tests reach in the directory that its calls and the HTTP API do not show:
//! a row as an earlier run left it, and hooks into the cache of what the server said, the touch
//! writer and the summaries being built. [`harness`] is the directory that tests run on without
//! the daemon.

pub mod harness;

use std::collections::{BTreeMap, HashMap};

use api_types::users::UserPresence;
use chrono::{DateTime, Utc};
use reseek_core::turns::Turn;
use reseek_shares::lock;
use soulseek_client::Client;
use tokio::sync::oneshot;

use crate::Directory;
pub use crate::group_cache::Reported;
pub use crate::groups::Facts;
use crate::touch::{self, Touch};

/// Writes `username`'s row as an earlier run left it, last seen at `seen_at`, with `status`
/// (presence, privileged) as said then, and takes it as read at startup. The calls only ever
/// write the time they run at.
pub async fn earlier_row(
  directory: &Directory,
  username: &str,
  seen_at: DateTime<Utc>,
  status: Option<(UserPresence, bool)>,
) {
  let row = touch::Pending {
    seen_at: Some(seen_at),
    creates: true,
    status: status.map(|(presence, privileged)| (presence, privileged, seen_at)),
    ..Default::default()
  };
  let batch = BTreeMap::from([(username.to_string(), row)]);
  directory
    .db
    .write(move |conn| touch::write(conn, &batch, &Default::default()))
    .await
    .expect("the row is written to users.db in memory");
  directory.known.added(username);
}

/// Fills the touch writer's channel until a touch that may be dropped is, with nothing between
/// that yields: a touch sent through [`Directory::touch`] drops silently when the channel is
/// full, so a test of what a dropped touch still does fills it here.
pub async fn fill_touch_writer(directory: &Directory) {
  while directory.toucher.send("someone", Touch::RoomMessage).await {}
}

/// Takes the reply to our own status request of `username` as the asker does, against `before`,
/// what the cache knew when it asked; says whether the caller is to push their summary. Which of
/// the asker and the client's event takes a reply first is a race no server can order.
pub fn status_fetched(
  directory: &Directory,
  username: &str,
  presence: UserPresence,
  is_privileged: bool,
  before: &Facts,
) -> bool {
  directory.status_fetched(username, presence, is_privileged, before)
}

/// What the cache knows of every user, which a test reads before a reply or fills in with
/// statistics no server sent.
pub fn reported(directory: &Directory) -> Reported {
  directory.groups.reported()
}

/// How many watches of each user completed while another caller waited for their turn: kept
/// only while someone waits, and shown nowhere else.
pub fn watch_counts(directory: &Directory) -> HashMap<String, u64> {
  lock(&directory.groups.watches).clone()
}

/// How many watches are on their way to the server: shown nowhere else.
pub fn watches_asked(directory: &Directory) -> usize {
  lock(&directory.groups.asking).len()
}

/// Whether the server knows `username`, asked as a profile refresh asks it, without the rest of
/// the refresh.
pub async fn exists(directory: &Directory, client: &Client, username: &str) -> bool {
  directory.exists(client, username).await
}

/// Holds `username`'s turn to have their summary built, as a build under way does, until the
/// turn is dropped: a push of their summary waits for it.
pub async fn hold_summary(directory: &Directory, username: &str) -> Turn {
  directory.summary_turns.take(username).await
}

/// Stops the next figure read once it has computed its figures, before it keeps them, until the
/// returned sender is used; the returned receiver says it got there.
pub fn pause_figures(directory: &Directory) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
  directory.figures.pause_next()
}
