//! How much was uploaded, in all and to each user, kept in memory so that answering a peer reads
//! no table. The figures are those of the succeeded uploads `transfers.db` holds, the ones taken
//! out of the listings included, until the retention deletes them for good.

use std::collections::HashMap;
use std::sync::Mutex;

use api_types::transfers::{TransferDirection, TransferOutcome};
use reseek_shares::db::{Database, DbError};
use reseek_shares::lock;
use rusqlite::Connection;

use super::categories::SUCCESSFUL;
use super::state::State;
use super::{Record, direction_text};

/// Uploads that succeeded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sent {
  /// how many files
  pub files: u64,
  /// their size in bytes
  pub bytes: u64,
}

impl Sent {
  fn add(&mut self, more: Self) {
    self.files = self.files.saturating_add(more.files);
    self.bytes = self.bytes.saturating_add(more.bytes);
  }
}

/// The succeeded uploads of every user, by username, and their sum.
#[derive(Debug, Default)]
struct Figures {
  total: Sent,
  by_user: HashMap<String, Sent>,
}

impl Figures {
  fn read(conn: &Connection) -> rusqlite::Result<Self> {
    let mut statement = conn.prepare(&format!(
      "SELECT Username, COUNT(*), SUM(BytesTransferred) FROM Transfers \
       WHERE Direction = ?1 AND {SUCCESSFUL} AND Username IS NOT NULL GROUP BY Username"
    ))?;
    let mut rows = statement.query([direction_text(TransferDirection::Upload)])?;
    let mut figures = Self::default();
    while let Some(row) = rows.next()? {
      let sent = Sent {
        files: row.get::<_, i64>(1)?.unsigned_abs(),
        bytes: row.get::<_, i64>(2)?.max(0).unsigned_abs(),
      };
      figures.add(row.get(0)?, sent);
    }
    Ok(figures)
  }

  fn add(&mut self, username: String, sent: Sent) {
    self.total.add(sent);
    self.by_user.entry(username).or_default().add(sent);
  }
}

/// The succeeded uploads of `transfers.db`, summed in memory.
///
/// Every change is made by the write that changes the table, while it holds the database's one
/// writer, so an upload that ends while old ones are deleted is counted once.
#[derive(Debug)]
pub struct SentTotals(Mutex<Figures>);

impl SentTotals {
  /// Sums the uploads `db` holds.
  pub async fn read(db: &Database) -> Result<Self, DbError> {
    db.read(Figures::read)
      .await
      .map(|figures| Self(Mutex::new(figures)))
  }

  /// Everything sent.
  pub fn total(&self) -> Sent {
    lock(&self.0).total
  }

  /// How many users anything was sent to.
  pub fn people(&self) -> usize {
    lock(&self.0).by_user.len()
  }

  /// What was sent to `username`.
  pub fn to(&self, username: &str) -> Sent {
    lock(&self.0)
      .by_user
      .get(username)
      .copied()
      .unwrap_or_default()
  }

  /// Counts `record` when it is an upload that succeeded. Called once per record, by the write
  /// that completed it, once committed.
  pub fn completed(&self, record: &Record) {
    if record.direction == TransferDirection::Upload
      && record.state == State::Completed(TransferOutcome::Succeeded)
    {
      let sent = Sent {
        files: 1,
        bytes: record.bytes_transferred,
      };
      lock(&self.0).add(record.username.clone(), sent);
    }
  }

  /// Runs `delete`, which deletes transfers, in a transaction on `conn` and sums what it left
  /// when it deleted any. Returns how many it deleted. A failure leaves the table and the sums as
  /// they were.
  pub(crate) fn deleting(
    &self,
    conn: &mut Connection,
    delete: impl FnOnce(&Connection) -> rusqlite::Result<usize>,
  ) -> rusqlite::Result<usize> {
    let tx = conn.transaction()?;
    let deleted = delete(&tx)?;
    let left = (deleted > 0).then(|| Figures::read(&tx)).transpose()?;
    tx.commit()?;
    if let Some(left) = left {
      *lock(&self.0) = left;
    }
    Ok(deleted)
  }
}

#[cfg(test)]
mod tests {
  use api_types::transfers::TransferStates;

  use super::*;
  use crate::fixtures::{Row, insert, transfers};

  const SUCCEEDED: TransferStates = TransferStates::Completed(TransferOutcome::Succeeded);

  fn sent(files: u64, bytes: u64) -> Sent {
    Sent { files, bytes }
  }

  #[tokio::test]
  async fn only_uploads_that_succeeded_are_summed_and_removed_ones_still_are() {
    let db = transfers().await;
    let row = |username: &str, direction, state, bytes, removed| {
      let mut row = Row::new(username, direction, state);
      row.bytes = bytes;
      row.removed = removed;
      row
    };
    let upload = TransferDirection::Upload;
    insert(
      &db,
      vec![
        row("alice", upload, SUCCEEDED, 700, false),
        row("alice", upload, SUCCEEDED, 300, true),
        row("Alice", upload, SUCCEEDED, 5, false),
        row("bob", TransferDirection::Download, SUCCEEDED, 40, false),
        row(
          "carol",
          upload,
          TransferStates::Completed(TransferOutcome::Aborted),
          50,
          false,
        ),
        row("dave", upload, TransferStates::InProgress, 60, false),
      ],
    )
    .await;
    let totals = SentTotals::read(&db).await.unwrap();
    assert_eq!(totals.total(), sent(3, 1005));
    assert_eq!(totals.people(), 2, "names differ by case");
    assert_eq!(totals.to("alice"), sent(2, 1000));
    assert_eq!(totals.to("carol"), Sent::default());
  }
}
