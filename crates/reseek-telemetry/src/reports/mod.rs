//! Reports over the transfer history in `transfers.db`: totals by outcome, a histogram over
//! time, rankings of users and of our shared directories, and the failures. Every report counts
//! a transfer by when it ended, removed ones included.
//!
//! A window includes its start and excludes its end, so a transfer that ended on the boundary
//! of two windows is counted in one of them.

mod failures;
mod histogram;
mod rankings;
mod summary;

pub use histogram::{HistogramError, Width};

use api_types::reports::TransferSummary;
use api_types::transfers::{TransferDirection, TransferOutcome, TransferState};
use chrono::{DateTime, Utc};
use reseek_shares::db::{self, Database};
use reseek_transfer_records::categories::Condition;
use reseek_transfer_records::direction_text;
use reseek_transfer_records::state::state_at;
use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

/// The first release; no transfer can have ended before it.
pub const GENESIS: &str = "2020-12-30T06:22:00Z";

/// [`GENESIS`] as a time.
pub fn genesis() -> DateTime<Utc> {
  GENESIS.parse().expect("the first release is RFC 3339")
}

/// The window a report covers, its ends as the API filled them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Window {
  /// the start, included
  pub since: DateTime<Utc>,
  /// the end, excluded
  pub before: DateTime<Utc>,
}

/// The aggregate columns a [`TransferSummary`] is read from, at the start of a row.
const SUMMARY: &str = "COALESCE(SUM(Size), 0), COUNT(*), COUNT(DISTINCT Username), \
                       COALESCE(AVG(AverageSpeed), 0), \
                       COALESCE(AVG(unixepoch(StartedAt) - unixepoch(EnqueuedAt)), 0), \
                       COALESCE(AVG(unixepoch(EndedAt) - unixepoch(StartedAt)), 0)";

/// The reports, read from `transfers.db`.
pub struct Reports {
  db: Database,
}

impl Reports {
  /// The reports over `db`.
  pub fn new(db: Database) -> Self {
    Self { db }
  }
}

/// How the finished transfer in the `State` column `i` of `row` ended; a row in a state that
/// is not finished is an error, since the reports only read finished ones.
fn outcome_at(row: &rusqlite::Row, i: usize) -> rusqlite::Result<TransferOutcome> {
  match state_at(row, i)? {
    TransferState::Completed(outcome) => Ok(outcome),
    other => Err(rusqlite::Error::FromSqlConversionFailure(
      i,
      rusqlite::types::Type::Integer,
      format!("{other} is not finished").into(),
    )),
  }
}

/// The [`TransferSummary`] of the [`SUMMARY`] columns starting at `at`.
fn summary_at(row: &rusqlite::Row, at: usize) -> rusqlite::Result<TransferSummary> {
  Ok(TransferSummary {
    total_bytes: row.get::<_, i64>(at)?.max(0).unsigned_abs(),
    count: row.get::<_, i64>(at + 1)?.max(0).unsigned_abs(),
    distinct_users: row.get::<_, i64>(at + 2)?.max(0).unsigned_abs(),
    average_speed: row.get(at + 3)?,
    average_wait: row.get(at + 4)?,
    average_duration: row.get(at + 5)?,
  })
}

/// A `WHERE` clause built a condition at a time, with its values.
#[derive(Default)]
struct Filter {
  conditions: Vec<String>,
  values: Vec<Value>,
}

impl Filter {
  /// Transfers that ended at `window`'s start or later and before its end.
  fn ended_in(mut self, window: Window) -> Self {
    self
      .conditions
      .push("EndedAt IS NOT NULL AND EndedAt >= ? AND EndedAt < ?".to_string());
    self.values.push(Value::Text(db::timestamp(window.since)));
    self.values.push(Value::Text(db::timestamp(window.before)));
    self
  }

  /// Transfers in the state category whose condition is `category`.
  fn states(mut self, category: &Condition) -> Self {
    self.conditions.push(category.to_string());
    self
  }

  /// Transfers going `direction`, or either way when `None`.
  fn direction(mut self, direction: Option<TransferDirection>) -> Self {
    if let Some(direction) = direction {
      self.conditions.push("Direction = ?".to_string());
      self
        .values
        .push(Value::Text(direction_text(direction).to_string()));
    }
    self
  }

  /// Transfers with `username`, or with anyone when `None`.
  fn username(mut self, username: Option<&str>) -> Self {
    if let Some(username) = username {
      self.conditions.push("Username = ?".to_string());
      self.values.push(Value::Text(username.to_string()));
    }
    self
  }

  /// Transfers that failed with exactly `exception`, or with anything when `None`.
  fn exception(mut self, exception: Option<&str>) -> Self {
    if let Some(exception) = exception {
      self.conditions.push("Exception = ?".to_string());
      self.values.push(Value::Text(exception.to_string()));
    }
    self
  }

  /// ` WHERE` and the conditions, or nothing without any.
  fn clause(&self) -> String {
    if self.conditions.is_empty() {
      String::new()
    } else {
      format!(" WHERE {}", self.conditions.join(" AND "))
    }
  }
}

/// The values of a page's `LIMIT ? OFFSET ?`; an offset too large for SQLite skips every row,
/// as `i64::MAX` does.
pub(super) fn page_values(limit: u32, offset: u64) -> [Value; 2] {
  [
    Value::Integer(limit.into()),
    Value::Integer(i64::try_from(offset).unwrap_or(i64::MAX)),
  ]
}

/// The count `sql` answers with `values` bound.
pub(super) fn count(conn: &Connection, sql: &str, values: &[Value]) -> rusqlite::Result<u64> {
  conn
    .query_row(sql, params_from_iter(values), |row| row.get::<_, i64>(0))
    .map(|n| n.max(0).unsigned_abs())
}

#[cfg(test)]
mod parity;

#[cfg(test)]
pub(super) mod tests {
  use chrono::{DateTime, TimeZone, Utc};

  use super::*;
  use reseek_transfer_records::fixtures::Row;

  /// Every time the databases store.
  pub fn all() -> Window {
    Window {
      since: db::earliest(),
      before: db::latest(),
    }
  }

  /// `hour:minute` on 2026-03-01, UTC.
  pub fn at(hour: u32, minute: u32) -> DateTime<Utc> {
    Utc
      .with_ymd_and_hms(2026, 3, 1, hour, minute, 0)
      .single()
      .expect("a time of day")
  }

  /// A finished transfer of `username` going `direction`, in the state `state`, that ended at
  /// `ended`.
  pub fn row(
    username: &str,
    direction: TransferDirection,
    state: TransferState,
    ended: DateTime<Utc>,
  ) -> Row {
    let mut row = Row::new(username, direction, state);
    row.requested_at = ended - chrono::Duration::hours(1);
    row.ended_at = Some(ended);
    row
  }
}
