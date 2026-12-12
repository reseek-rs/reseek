//! Searching what was said: a full-text query over the private messages, the room messages, or
//! both, newest first, each hit with the matching part of its text marked. Room messages of
//! blocked users are left out, as the rooms show them collapsed.

use api_types::messaging::{
  MessageHit, MessageHitKind, MessageSearchKind, MessageSearchQuery, MessageSearchResults,
};
use std::sync::{Arc, Mutex};

use reseek_shares::lock;
use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

use super::Messaging;
use crate::db::{enum_at, enum_text, read_timestamp};
use crate::error::ServiceError;

/// Where a snippet's match starts and ends before it is escaped.
const OPEN: char = '\u{1}';
const CLOSE: char = '\u{2}';

/// How many words a snippet holds around a match.
const SNIPPET_WORDS: u32 = 12;

/// `snippet` of `message` with what HTML reads as markup escaped, and the match markers turned
/// into `<mark>`. A message that holds a marker character itself has its snippet answered
/// without marks, since its markers cannot be told from its text.
fn snippet_html(snippet: &str, message: &str) -> String {
  let marked = !message.contains([OPEN, CLOSE]);
  let mut escaped = String::with_capacity(snippet.len());
  for c in snippet.chars() {
    match c {
      '&' => escaped.push_str("&amp;"),
      '<' => escaped.push_str("&lt;"),
      '>' => escaped.push_str("&gt;"),
      '"' => escaped.push_str("&quot;"),
      '\'' => escaped.push_str("&#39;"),
      OPEN if marked => escaped.push_str("<mark>"),
      CLOSE if marked => escaped.push_str("</mark>"),
      OPEN | CLOSE => {}
      c => escaped.push(c),
    }
  }
  escaped
}

/// The statement finding the hits `query` asks for, with its values; `None` when no kind of
/// message can match.
fn statement(query: &MessageSearchQuery) -> Option<(String, Vec<Value>)> {
  let mut values = vec![Value::Text(query.q.clone())];
  let snippet =
    |table: &str| format!("snippet({table}, 0, '{OPEN}', '{CLOSE}', '…', {SNIPPET_WORDS})");
  let mut parts = Vec::new();
  if query.kind != MessageSearchKind::Rooms && query.room.is_none() {
    let mut filter = String::new();
    if let Some(username) = &query.username {
      values.push(Value::Text(username.clone()));
      filter = format!(" AND m.username = ?{}", values.len());
    }
    parts.push(format!(
      "SELECT '{}', m.username, NULL, m.timestamp, m.message, m.local_id, {} \
       FROM private_messages_fts JOIN private_messages m ON m.local_id = private_messages_fts.rowid \
       WHERE private_messages_fts MATCH ?1{filter}",
      enum_text(MessageHitKind::Private),
      snippet("private_messages_fts")
    ));
  }
  if query.kind != MessageSearchKind::Private {
    let mut filter = String::from(" AND m.hidden = 0");
    if let Some(room) = &query.room {
      values.push(Value::Text(room.clone()));
      filter.push_str(&format!(" AND m.room_name = ?{}", values.len()));
    }
    if let Some(username) = &query.username {
      values.push(Value::Text(username.clone()));
      filter.push_str(&format!(" AND m.username = ?{}", values.len()));
    }
    parts.push(format!(
      "SELECT '{}', m.username, m.room_name, m.timestamp, m.message, m.local_id, {} \
       FROM room_messages_fts JOIN room_messages m ON m.local_id = room_messages_fts.rowid \
       WHERE room_messages_fts MATCH ?1{filter}",
      enum_text(MessageHitKind::Room),
      snippet("room_messages_fts")
    ));
  }
  (!parts.is_empty()).then(|| (parts.join(" UNION ALL "), values))
}

/// The hits `query` asks for, and how many there are on every page.
fn search(conn: &Connection, query: &MessageSearchQuery) -> rusqlite::Result<MessageSearchResults> {
  let Some((hits, mut values)) = statement(query) else {
    return Ok(MessageSearchResults {
      hits: Vec::new(),
      total: 0,
    });
  };
  let total: i64 = conn.query_row(
    &format!("SELECT COUNT(*) FROM ({hits})"),
    params_from_iter(&values),
    |row| row.get(0),
  )?;
  values.push(Value::Integer(i64::from(query.limit)));
  values.push(Value::Integer(i64::from(query.offset)));
  let page = format!(
    "SELECT * FROM ({hits}) ORDER BY 4 DESC, 6 DESC LIMIT ?{} OFFSET ?{}",
    values.len() - 1,
    values.len()
  );
  let hits = conn
    .prepare(&page)?
    .query_map(params_from_iter(&values), |row| {
      let message: String = row.get(4)?;
      Ok(MessageHit {
        kind: enum_at(row, 0)?,
        username: row.get(1)?,
        room: row.get(2)?,
        timestamp: read_timestamp(&row.get::<_, String>(3)?)?,
        snippet: snippet_html(&row.get::<_, String>(6)?, &message),
        message,
        local_id: row.get(5)?,
      })
    })?
    .collect::<rusqlite::Result<_>>()?;
  Ok(MessageSearchResults {
    hits,
    total: total.max(0).unsigned_abs(),
  })
}

/// The full-text indexes of the messages.
const INDEXES: [&str; 2] = ["private_messages_fts", "room_messages_fts"];

/// Empty copies, in memory, of the message indexes as `messaging.db` defines them, made once
/// when the database opens. A query is run against them before the search, so a failure there
/// is the query's own and never the database's.
#[derive(Clone)]
pub(super) struct Probe(Arc<Mutex<Connection>>);

impl Probe {
  /// Copies of the indexes `conn` defines; fails when they could not be read or copied.
  pub(super) fn of(conn: &Connection) -> rusqlite::Result<Self> {
    let probe = Connection::open_in_memory()?;
    for index in INDEXES {
      let definition: String = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
        [index],
        |row| row.get(0),
      )?;
      probe.execute_batch(&definition)?;
    }
    Ok(Self(Arc::new(Mutex::new(probe))))
  }

  /// Whether SQLite reads `q` as a search of every index; the error says why not. It blocks.
  fn check(&self, q: &str) -> Result<(), rusqlite::Error> {
    let probe = lock(&self.0);
    for index in INDEXES {
      probe.query_row(
        &format!("SELECT COUNT(*) FROM {index} WHERE {index} MATCH ?1"),
        [q],
        |_| Ok(()),
      )?;
    }
    Ok(())
  }
}

impl Messaging {
  pub(super) async fn search(
    &self,
    query: MessageSearchQuery,
  ) -> Result<MessageSearchResults, ServiceError> {
    let probe = self.probe.clone();
    let found = self
      .db
      .read(move |conn| match probe.check(&query.q) {
        Ok(()) => search(conn, &query).map(Ok),
        Err(refused) => Ok(Err(refused)),
      })
      .await
      .map_err(ServiceError::internal)?;
    found
      .map_err(|e| ServiceError::bad_request(format!("The value of q is not a valid search: {e}")))
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::messaging::conversations::store::{self, Inbound};
  use crate::messaging::rooms::history::{self, Arrived};

  fn query(q: &str, kind: MessageSearchKind) -> MessageSearchQuery {
    MessageSearchQuery {
      q: q.into(),
      kind,
      room: None,
      username: None,
      offset: 0,
      limit: 50,
    }
  }

  #[test]
  fn a_message_holding_a_marker_character_has_no_marks() {
    assert_eq!(
      snippet_html("x \u{1}floyd\u{2}", "x floyd"),
      "x <mark>floyd</mark>"
    );
    assert_eq!(
      snippet_html("\u{1}a\u{2} \u{1}floyd\u{2}", "\u{1}a\u{2} floyd"),
      "a floyd"
    );
  }

  #[tokio::test]
  async fn private_and_room_messages_are_found_with_their_match_marked() {
    let db = crate::db::Database::memory(&crate::messaging::SCHEMA).await;
    db.write(|conn| {
      store::receive(
        conn,
        &Inbound {
          id: 1,
          timestamp: "2026-10-26T10:00:00Z".parse().unwrap(),
          username: "alice".into(),
          message: "have you heard <Animals> by pink floyd?".into(),
          replayed: false,
        },
      )?;
      for (who, text, hidden) in [
        ("bob", "Pink Floyd live tonight", false),
        ("mallory", "pink floyd spam", true),
      ] {
        history::insert(
          conn,
          &Arrived {
            room: "indie".into(),
            timestamp: "2026-10-26T11:00:00Z".parse().unwrap(),
            username: who.into(),
            message: text.into(),
            is_self: false,
            is_mention: false,
            hidden,
          },
        )?;
      }
      Ok(())
    })
    .await
    .unwrap();
    let found = db
      .read(|conn| search(conn, &query("\"pink floyd\"", MessageSearchKind::All)))
      .await
      .unwrap();
    assert_eq!(found.total, 2, "the hidden message is left out");
    assert_eq!(found.hits[0].kind, MessageHitKind::Room, "newest first");
    assert_eq!(found.hits[0].room.as_deref(), Some("indie"));
    let private = &found.hits[1];
    assert_eq!(private.username, "alice");
    assert_eq!(
      private.snippet,
      "have you heard &lt;Animals&gt; by <mark>pink floyd</mark>?"
    );
    let rooms_only = db
      .read(|conn| search(conn, &query("floyd", MessageSearchKind::Rooms)))
      .await
      .unwrap();
    assert_eq!(rooms_only.total, 1);
    let typing = db
      .read(|conn| search(conn, &query("\"pink\" \"flo\"*", MessageSearchKind::All)))
      .await
      .unwrap();
    assert_eq!(
      typing.total, 2,
      "quoted words, the last one still being typed"
    );
    let probe = db.read(Probe::of).await.unwrap();
    for plain in ["\"sys-admin\" \"a:b\"*", "\"--\"*", "\"pink\" \"--\"*"] {
      assert!(
        probe.check(plain).is_ok(),
        "{plain} is a search of plain words"
      );
    }
    let checked = [
      probe.check("\"pink floyd\" OR message:animals").is_ok(),
      probe.check("\"open").is_ok(),
      probe.check("nosuchcolumn:x").is_ok(),
    ];
    assert_eq!(
      checked,
      [true, false, false],
      "a column the indexes have, an unclosed phrase, a column they lack"
    );
  }

  #[tokio::test]
  async fn a_query_sqlite_cannot_read_is_the_callers_mistake() {
    let app = crate::testing::app(crate::testing::TRUSTED, &[]).await;
    let get =
      |q: &str| crate::testing::request("GET", &format!("/api/v0/messages/search?q={q}"), None);
    let bad = app.send(get("%22open")).await;
    assert_eq!(bad.status, 400, "{:?}", bad.body);
    assert_eq!(app.send(get("floyd")).await.status, 200);
  }
}
