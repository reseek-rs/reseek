//! Forgetting users not seen for `retention.users`, unless we keep something about them: a
//! block, notes, a group, being a buddy or being muted.

use chrono::{DateTime, Utc};
use rusqlite::Connection;

use reseek_shares::db::timestamp;

/// Deletes the users last seen before `before` that have nothing of ours, and returns them.
pub fn prune(conn: &Connection, before: DateTime<Utc>) -> rusqlite::Result<Vec<String>> {
  let mut statement = conn.prepare_cached(
    "DELETE FROM users WHERE last_seen_at < ?1 AND notes = '' AND buddy = 0 AND muted = 0 \
     AND username NOT IN (SELECT username FROM blocks) \
     AND username NOT IN (SELECT username FROM memberships) RETURNING username",
  )?;
  let rows = statement.query_map([timestamp(before)], |row| row.get(0))?;
  rows.collect()
}

#[cfg(test)]
mod tests {
  use super::super::blocking;
  use super::super::store::{Change, change, ensure};
  use super::*;
  use crate::testing::harness::users_db;
  use api_types::users::blocking::{Block, BlockScope, BlockSource};

  #[tokio::test]
  async fn only_users_with_nothing_of_ours_are_forgotten() {
    let db = users_db().await;
    let old: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    let mut pruned = db
      .write(move |conn| {
        for name in ["plain", "noted", "grouped", "buddy", "muted", "blocked"] {
          ensure(conn, name, old, &Default::default())?;
        }
        ensure(
          conn,
          "recent",
          old + chrono::Duration::days(60),
          &Default::default(),
        )?;
        let known = Default::default();
        change(conn, "noted", &Change::Notes("x".into()), old, &known)?;
        change(
          conn,
          "grouped",
          &Change::Groups(vec!["friends".into()]),
          old,
          &known,
        )?;
        let buddy = Change::Buddy(Some(Default::default()));
        change(conn, "buddy", &buddy, old, &known)?;
        change(conn, "muted", &Change::Muted(true), old, &known)?;
        let block = Block {
          username: "blocked".into(),
          reason: String::new(),
          scopes: vec![BlockScope::Uploads],
          addresses: Vec::new(),
          created_at: Some(old),
          expires_at: None,
          created_by: Some("admin".into()),
          source: BlockSource::Api,
        };
        blocking::store(conn, &block, old, &Default::default())?;
        prune(conn, old + chrono::Duration::days(30))
      })
      .await
      .unwrap();
    pruned.sort();
    assert_eq!(pruned, ["plain"]);
  }
}
