//! What the transfer history says about users: each user's figures, the counts the directory
//! sorts and filters by, a user's transfers page by page, and removing them from the listings.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use api_types::Page;
use api_types::transfers::{SortOrder, Transfer, TransferDirection, TransferSort};
use api_types::users::{TransferFigures, UserFigures, UserTransfersQuery};
use reseek_core::keyset::Before;
use reseek_shares::lock;
use rusqlite::params_from_iter;
use rusqlite::types::Value;

use super::MessagingReads;
use reseek_shares::db::{Database, DbError, read_timestamp};
use reseek_transfer_records::categories::{
  COMPLETED, FAILED, IN_PROGRESS, QUEUED, SUCCESSFUL, condition,
};
use reseek_transfer_records::listing::order_by;
use reseek_transfer_records::{COLUMNS, direction_text, readable, transfer};

/// How long a user's figures are reused.
const FIGURES_FOR: Duration = Duration::from_secs(5);

/// A user's figures from the transfer history, the message counts left at zero.
pub async fn figures(transfers: &Database, username: &str) -> Result<UserFigures, DbError> {
  let username = username.to_string();
  transfers
    .read(move |conn| {
      let sql = format!(
        "SELECT Direction, \
           SUM(CASE WHEN {SUCCESSFUL} THEN 1 ELSE 0 END), \
           SUM(CASE WHEN {FAILED} THEN 1 ELSE 0 END), \
           SUM(CASE WHEN {IN_PROGRESS} AND Removed = 0 THEN 1 ELSE 0 END), \
           SUM(CASE WHEN {QUEUED} AND Removed = 0 THEN 1 ELSE 0 END), \
           SUM(CASE WHEN {SUCCESSFUL} THEN BytesTransferred ELSE 0 END), \
           MAX(RequestedAt) \
         FROM Transfers WHERE Username = ?1 GROUP BY Direction"
      );
      let mut statement = conn.prepare_cached(&sql)?;
      let mut rows = statement.query([&username])?;
      let mut figures = UserFigures {
        downloads: TransferFigures::default(),
        uploads: TransferFigures::default(),
        last_transfer_at: None,
        messages: Default::default(),
        last_message_at: None,
      };
      while let Some(row) = rows.next()? {
        let side = match reseek_transfer_records::direction_at(row, 0)? {
          TransferDirection::Download => &mut figures.downloads,
          TransferDirection::Upload => &mut figures.uploads,
        };
        side.counts.succeeded = row.get(1)?;
        side.counts.failed = row.get(2)?;
        side.counts.active = row.get(3)?;
        side.counts.queued = row.get(4)?;
        side.bytes = row.get::<_, i64>(5)?.max(0).unsigned_abs();
        if let Some(text) = row.get::<_, Option<String>>(6)? {
          let at = read_timestamp(&text)?;
          figures.last_transfer_at = Some(figures.last_transfer_at.map_or(at, |t| t.max(at)));
        }
      }
      Ok(figures)
    })
    .await
}

/// Figures computed lately, by username, each kept for five seconds.
#[derive(Default)]
pub struct FigureCache {
  entries: Mutex<HashMap<String, (Instant, UserFigures)>>,
}

impl FigureCache {
  /// `username`'s figures from `transfers` and `messaging`, computed again when the kept ones
  /// are older than five seconds.
  pub async fn get(
    &self,
    transfers: &Database,
    messaging: &MessagingReads,
    username: &str,
  ) -> Result<UserFigures, DbError> {
    let kept = lock(&self.entries)
      .get(username)
      .filter(|(at, _)| at.elapsed() < FIGURES_FOR)
      .map(|(_, figures)| figures.clone());
    if let Some(figures) = kept {
      return Ok(figures);
    }
    let mut fresh = figures(transfers, username).await?;
    (fresh.messages, fresh.last_message_at) = (messaging.figures)(username).await?;
    let mut entries = lock(&self.entries);
    entries.retain(|_, (at, _)| at.elapsed() < FIGURES_FOR);
    entries.insert(username.to_string(), (Instant::now(), fresh.clone()));
    Ok(fresh)
  }

  /// Forgets `username`'s figures.
  pub fn forget(&self, username: &str) {
    lock(&self.entries).remove(username);
  }
}

/// The succeeded downloads and uploads of every user with a transfer, by username.
pub async fn succeeded_by_user(
  transfers: &Database,
) -> Result<HashMap<String, (u32, u32)>, DbError> {
  transfers
    .read(|conn| {
      let sql = format!(
        "SELECT Username, \
           SUM(CASE WHEN Direction = 'Download' AND {SUCCESSFUL} THEN 1 ELSE 0 END), \
           SUM(CASE WHEN Direction = 'Upload' AND {SUCCESSFUL} THEN 1 ELSE 0 END) \
         FROM Transfers WHERE Username IS NOT NULL GROUP BY Username"
      );
      let mut statement = conn.prepare_cached(&sql)?;
      let rows = statement.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, (row.get(1)?, row.get(2)?)))
      })?;
      rows.collect()
    })
    .await
}

/// A page of `username`'s transfers in the order `query` asks for, removed ones included.
pub async fn page(
  transfers: &Database,
  username: &str,
  query: UserTransfersQuery,
) -> Result<Page<Transfer>, DbError> {
  let mut filter = String::from("Username = ?1");
  let mut values = vec![Value::Text(username.to_string())];
  if let Some(direction) = query.direction {
    values.push(Value::Text(direction_text(direction).to_string()));
    filter.push_str(&format!(" AND Direction = ?{}", values.len()));
  }
  if let Some(category) = query.state {
    filter.push_str(&format!(" AND {}", condition(category)));
  }
  let order = order_by(
    query.sort,
    query.order.unwrap_or(match query.sort {
      TransferSort::Username | TransferSort::Filename => SortOrder::Asc,
      TransferSort::RequestedAt
      | TransferSort::EndedAt
      | TransferSort::Size
      | TransferSort::Progress => SortOrder::Desc,
    }),
  );
  transfers
    .read(move |conn| {
      let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM Transfers WHERE {filter}"),
        params_from_iter(&values),
        |row| row.get(0),
      )?;
      let mut paged = values.clone();
      paged.push(Value::Integer(i64::from(query.limit)));
      paged.push(Value::Integer(
        i64::try_from(query.offset).unwrap_or(i64::MAX),
      ));
      let sql = format!(
        "SELECT {COLUMNS} FROM Transfers WHERE {filter} ORDER BY {order} LIMIT ?{} OFFSET ?{}",
        paged.len() - 1,
        paged.len()
      );
      let mut statement = conn.prepare(&sql)?;
      let rows = statement.query_map(params_from_iter(&paged), |row| readable(row, transfer))?;
      Ok(Page {
        items: rows
          .filter_map(Result::transpose)
          .collect::<rusqlite::Result<_>>()?,
        total: total.unsigned_abs(),
      })
    })
    .await
}

/// When a transfer's line of a user's activity is shown at: when it ended, or was asked for
/// while it has not.
const SHOWN_AT: &str = "COALESCE(EndedAt, RequestedAt)";

/// The newest `limit` of `username`'s transfers by [`SHOWN_AT`], removed ones included, from
/// `before` on when it is given: newest first, those of one time by id. The total is of all of
/// them, whatever `before` is.
pub async fn latest(
  transfers: &Database,
  username: &str,
  before: Option<Before>,
  limit: u64,
) -> Result<Page<Transfer>, DbError> {
  let mut values = vec![Value::Text(username.to_string())];
  transfers
    .read(move |conn| {
      let total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM Transfers WHERE Username = ?1",
        params_from_iter(&values),
        |row| row.get(0),
      )?;
      let from = before.map_or_else(String::new, |before| {
        format!(" AND {}", before.condition(SHOWN_AT, "Id", &mut values))
      });
      values.push(Value::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
      let sql = format!(
        "SELECT {COLUMNS} FROM Transfers WHERE Username = ?1{from} \
         ORDER BY {SHOWN_AT} DESC, Id ASC LIMIT ?{}",
        values.len()
      );
      let mut statement = conn.prepare(&sql)?;
      let rows = statement.query_map(params_from_iter(&values), |row| readable(row, transfer))?;
      Ok(Page {
        items: rows
          .filter_map(Result::transpose)
          .collect::<rusqlite::Result<_>>()?,
        total: total.unsigned_abs(),
      })
    })
    .await
}

/// Takes every finished transfer with `username` out of the listings, keeping them for the
/// reports. The ones not finished are the engines' to stop and take out as they end, since
/// their tasks still write them.
pub async fn remove_all(transfers: &Database, username: &str) -> Result<usize, DbError> {
  let username = username.to_string();
  transfers
    .write(move |conn| {
      conn.execute(
        &format!(
          "UPDATE Transfers SET Removed = 1, RemovedAt = ?2 WHERE Username = ?1 AND Removed = 0 \
           AND {COMPLETED}"
        ),
        rusqlite::params![username, reseek_shares::db::timestamp(chrono::Utc::now())],
      )
    })
    .await
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::transfers::{TransferDirection, TransferStateCategory};
  use api_types::transfers::{TransferOutcome, TransferStates};
  use reseek_transfer_records::fixtures::{Row, insert, transfers};

  #[tokio::test]
  async fn figures_count_each_category_with_removed_rows_only_in_the_history() {
    let db = transfers().await;
    let download = |state| Row::new("alice", TransferDirection::Download, state);
    let mut succeeded = download(TransferStates::Completed(TransferOutcome::Succeeded));
    succeeded.bytes = 700;
    let mut removed = download(TransferStates::Completed(TransferOutcome::Succeeded));
    removed.bytes = 300;
    removed.removed = true;
    let mut gone_queue = download(TransferStates::QueuedRemotely);
    gone_queue.removed = true;
    let mut latest = Row::new(
      "alice",
      TransferDirection::Upload,
      TransferStates::Completed(TransferOutcome::Errored),
    );
    latest.requested_at = "2026-03-01T00:00:00Z".parse().unwrap();
    insert(
      &db,
      vec![
        succeeded,
        removed,
        download(TransferStates::Completed(TransferOutcome::Cancelled)),
        download(TransferStates::Completed(TransferOutcome::Aborted)),
        download(TransferStates::InProgress),
        download(TransferStates::QueuedLocally),
        gone_queue,
        latest,
        Row::new(
          "bob",
          TransferDirection::Download,
          TransferStates::Completed(TransferOutcome::Succeeded),
        ),
      ],
    )
    .await;
    let alice = figures(&db, "alice").await.unwrap();
    let downloads = &alice.downloads;
    assert_eq!(downloads.counts.succeeded, 2);
    assert_eq!(downloads.counts.failed, 2);
    assert_eq!(downloads.counts.active, 1);
    assert_eq!(downloads.counts.queued, 1, "a removed queued one is gone");
    assert_eq!(downloads.bytes, 1000);
    assert_eq!(alice.uploads.counts.failed, 1);
    assert_eq!(
      alice.last_transfer_at,
      Some("2026-03-01T00:00:00Z".parse().unwrap())
    );
    let by_user = succeeded_by_user(&db).await.unwrap();
    assert_eq!(by_user["alice"], (2, 0));
    assert_eq!(by_user["bob"], (1, 0));

    let failed = page(
      &db,
      "alice",
      UserTransfersQuery {
        direction: Some(TransferDirection::Download),
        state: Some(TransferStateCategory::Failed),
        sort: TransferSort::RequestedAt,
        order: None,
        offset: 0,
        limit: 1,
      },
    )
    .await
    .unwrap();
    assert_eq!(failed.total, 2);
    assert_eq!(failed.items.len(), 1);
    assert_eq!(
      remove_all(&db, "alice").await.unwrap(),
      4,
      "the removed ones stay as they are, and the unfinished ones listed"
    );
  }

  #[tokio::test]
  async fn a_page_of_a_user_s_transfers_is_cut_after_the_sort() {
    let db = transfers().await;
    let sized = |size, day: u32| {
      let mut row = Row::new(
        "alice",
        TransferDirection::Download,
        TransferStates::Completed(TransferOutcome::Succeeded),
      );
      row.size = size;
      // 150 of 300, 100 of 100, 150 of 200
      row.bytes = size.min(150);
      row.requested_at = format!("2026-01-{day:02}T00:00:00Z").parse().unwrap();
      row
    };
    insert(&db, vec![sized(300, 1), sized(100, 3), sized(200, 2)]).await;
    let sizes = |sort, order| {
      let db = db.clone();
      async move {
        let query = UserTransfersQuery {
          direction: None,
          state: None,
          sort,
          order,
          offset: 0,
          limit: 2,
        };
        let page = page(&db, "alice", query).await.unwrap();
        assert_eq!(page.total, 3);
        page.items.iter().map(|t| t.size).collect::<Vec<_>>()
      }
    };
    assert_eq!(
      sizes(TransferSort::RequestedAt, None).await,
      [100, 200],
      "newest first"
    );
    assert_eq!(sizes(TransferSort::Size, None).await, [300, 200]);
    assert_eq!(
      sizes(TransferSort::Size, Some(SortOrder::Asc)).await,
      [100, 200]
    );
    assert_eq!(
      sizes(TransferSort::Progress, None).await,
      [100, 200],
      "the most complete first, whatever the size"
    );
  }
}
