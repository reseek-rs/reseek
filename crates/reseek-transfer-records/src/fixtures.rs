//! Transfer rows written straight into a test database, for the reports and the users
//! directory that read them, and a transfer as the client reports it.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use api_types::transfers::{TransferDirection, TransferStates};
use chrono::{DateTime, Utc};
use reseek_shares::db::{Database, timestamp};
use rusqlite::params;
use uuid::Uuid;

use super::direction_text;
use super::state::column;

/// One row of `Transfers`, everything but the user, direction and state defaulted.
#[derive(Clone, Debug)]
pub struct Row {
  /// the id, random
  pub id: Uuid,
  /// the peer
  pub username: String,
  /// which way
  pub direction: TransferDirection,
  /// the remote filename, `@@share\dir\file.mp3`
  pub filename: String,
  /// bytes, 100
  pub size: i64,
  /// the state
  pub state: TransferStates,
  /// 2026-01-01
  pub requested_at: DateTime<Utc>,
  /// none
  pub enqueued_at: Option<DateTime<Utc>>,
  /// none
  pub started_at: Option<DateTime<Utc>>,
  /// none
  pub ended_at: Option<DateTime<Utc>>,
  /// bytes moved, 0
  pub bytes: i64,
  /// bytes per second, 0
  pub speed: f64,
  /// none
  pub exception: Option<String>,
  /// false
  pub removed: bool,
}

impl Row {
  /// A row of `username` going `direction` in `state`.
  pub fn new(username: &str, direction: TransferDirection, state: TransferStates) -> Self {
    Self {
      id: Uuid::new_v4(),
      username: username.to_string(),
      direction,
      filename: "@@share\\dir\\file.mp3".to_string(),
      size: 100,
      state,
      requested_at: "2026-01-01T00:00:00Z".parse().unwrap(),
      enqueued_at: None,
      started_at: None,
      ended_at: None,
      bytes: 0,
      speed: 0.0,
      exception: None,
      removed: false,
    }
  }
}

/// An empty `transfers.db` in memory.
pub async fn transfers() -> Database {
  Database::memory(&super::SCHEMA).await
}

/// Writes `rows` into `db`.
pub async fn insert(db: &Database, rows: Vec<Row>) {
  db.write(move |conn| {
    let tx = conn.transaction()?;
    for row in &rows {
      let time = |t: Option<DateTime<Utc>>| t.map(timestamp);
      tx.execute(
        "INSERT INTO Transfers (Id, Username, Direction, Filename, Size, State, \
         StateDescription, RequestedAt, EnqueuedAt, StartedAt, EndedAt, BytesTransferred, \
         AverageSpeed, Exception, Removed) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        params![
          row.id.to_string(),
          row.username,
          direction_text(row.direction),
          row.filename,
          row.size,
          column(row.state),
          row.state.as_str(),
          timestamp(row.requested_at),
          time(row.enqueued_at),
          time(row.started_at),
          time(row.ended_at),
          row.bytes,
          row.speed,
          row.exception,
          row.removed,
        ],
      )?;
    }
    tx.commit()
  })
  .await
  .unwrap();
}

/// A download of `a.flac` from bob as the client reports it while queued here, for a test of
/// what takes the client's snapshots; the test sets the fields it looks at.
pub fn transfer_snapshot() -> soulseek_client::transfer::Transfer {
  use soulseek_client::transfer::{Direction, State, Transfer};
  Transfer {
    direction: Direction::Download,
    username: "bob".into(),
    filename: "a.flac".into(),
    token: 1,
    remote_token: None,
    state: State::QueuedLocally,
    size: 100,
    start_offset: 0,
    bytes_transferred: 0,
    bytes_remaining: 100,
    percent_complete: 0.0,
    average_speed: 0.0,
    current_speed: 0.0,
    start_time: None,
    end_time: None,
    elapsed_time: None,
    remaining_time: None,
    address: None,
    closed_by_peer: None,
    error: None,
  }
}
