//! Where a newest-first read takes up again: after the row an earlier read ended on, by time
//! and then by id, so each read costs what it gives and not what came before it.

use chrono::{DateTime, Utc};
use reseek_shares::db;
use rusqlite::types::Value;

/// Where a newest-first read starts: at the rows older than `at`, with `ties` of those at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Before {
  /// the time the read starts under
  pub at: DateTime<Utc>,
  /// what it gives of the rows at that time
  pub ties: Ties,
}

/// Which of the rows at the time of a [`Before`] a read still gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ties {
  /// every one
  All,
  /// none
  None,
  /// the ones whose id sorts after this one
  After(String),
}

impl Before {
  /// The SQL condition that holds for the rows the read gives, `at` and `id` being the
  /// columns or expressions of a row's time, stored as [`db::timestamp`] writes it, and of its
  /// id. Its values are pushed onto `values` and named by their place in it, as `?N`.
  pub fn condition(&self, at: &str, id: &str, values: &mut Vec<Value>) -> String {
    values.push(Value::Text(db::timestamp(self.at)));
    let time = values.len();
    match &self.ties {
      Ties::All => format!("{at} <= ?{time}"),
      Ties::None => format!("{at} < ?{time}"),
      Ties::After(last) => {
        values.push(Value::Text(last.clone()));
        let last = values.len();
        format!("({at} < ?{time} OR ({at} = ?{time} AND {id} > ?{last}))")
      }
    }
  }

  /// Whether the read gives a row of the time `at` and the id `id`.
  pub fn holds(&self, at: DateTime<Utc>, id: &str) -> bool {
    at < self.at
      || (at == self.at
        && match &self.ties {
          Ties::All => true,
          Ties::None => false,
          Ties::After(last) => id > last.as_str(),
        })
  }
}
