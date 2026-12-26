//! What the daemon's tests reach in the directory that its calls and the HTTP API do not show:
//! a row as an earlier run left it, and hooks into the cache of what the server said, the touch
//! writer and the summaries being built. [`harness`] is the directory that tests run on without
//! the daemon.

pub mod harness;

use std::collections::{BTreeMap, HashMap};

use api_types::state::UserStatistics;
use api_types::users::blocking::Block;
use api_types::users::{Buddy, UserPresence};
use chrono::{DateTime, Utc};
use reseek_core::turns::Turn;
use reseek_shares::lock;
use rusqlite::Connection;
use soulseek_client::Client;
use tokio::sync::oneshot;

use crate::Directory;
use crate::blocking;
pub use crate::group_cache::Reported;
pub use crate::groups::Facts;
use crate::store::{self, Change};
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

/// A user as an earlier run left them, for [`write_earlier_rows`].
#[derive(Clone, Debug)]
pub struct EarlierUser {
  /// the user
  pub username: String,
  /// when we first dealt with them
  pub first_seen_at: DateTime<Utc>,
  /// when we last dealt with them, which is also when the server last spoke of them
  pub last_seen_at: DateTime<Utc>,
  /// the presence the server last gave, and whether it called them privileged
  pub status: Option<(UserPresence, bool)>,
  /// the statistics the server last gave
  pub statistics: Option<UserStatistics>,
  /// their country from a room member list
  pub country: Option<String>,
  /// our notes, when we wrote any
  pub notes: Option<String>,
  /// the groups we put them in, by name
  pub groups: Vec<String>,
  /// they are our buddy, and how
  pub buddy: Option<Buddy>,
  /// our block of them, which names them and who made it
  pub block: Option<Block>,
}

/// Writes the rows of `users` into a `users.db` no directory has open, each through the write
/// the directory makes for it: the touches that make and fill in a row, then what we set on it.
/// The seeder of an application directory for performance runs (`examples/seed.rs` of `reseek`)
/// fills the users list with it.
pub fn write_earlier_rows(conn: &mut Connection, users: &[EarlierUser]) -> rusqlite::Result<()> {
  let reported = Reported::default();
  let met = users
    .iter()
    .map(|user| {
      let first = touch::Pending {
        seen_at: Some(user.first_seen_at),
        creates: true,
        ..Default::default()
      };
      (user.username.clone(), first)
    })
    .collect();
  touch::write(conn, &met, &reported)?;
  let dealt_with = users
    .iter()
    .map(|user| {
      let at = user.last_seen_at;
      let last = touch::Pending {
        seen_at: Some(at),
        dealt_at: Some(at),
        status: user
          .status
          .map(|(presence, privileged)| (presence, privileged, at)),
        statistics: user.statistics.clone().map(|statistics| (statistics, at)),
        ..Default::default()
      };
      (user.username.clone(), last)
    })
    .collect();
  touch::write(conn, &dealt_with, &reported)?;
  let tx = conn.transaction()?;
  for user in users {
    if let Some(code) = &user.country {
      store::set_country(&tx, &user.username, code)?;
    }
  }
  tx.commit()?;
  for user in users {
    let changes = [
      user.notes.clone().map(Change::Notes),
      (!user.groups.is_empty()).then(|| Change::Groups(user.groups.clone())),
      user.buddy.map(|buddy| Change::Buddy(Some(buddy))),
    ];
    for change in changes.into_iter().flatten() {
      store::change(conn, &user.username, &change, user.last_seen_at, &reported)?;
    }
    if let Some(block) = &user.block {
      blocking::store(conn, block, user.last_seen_at, &reported)?;
    }
  }
  Ok(())
}
