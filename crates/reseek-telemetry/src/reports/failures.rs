//! The transfers that failed, listed by when they ended and counted by their error message. A
//! failed transfer is one that was canceled, timed out, errored, was rejected or aborted; its
//! message is read as stored, which is already without the transfer library's prefix.

use api_types::Page;
use api_types::reports::{ExceptionCount, ExceptionsQuery, ParetoQuery, TransferExceptionDetail};
use api_types::transfers::SortOrder;
use reseek_shares::db::{self, DbError};
use reseek_transfer_records::categories::FAILED;
use reseek_transfer_records::state::state_at;
use reseek_transfer_records::{direction_at, text_at};
use rusqlite::types::Type;
use rusqlite::{Connection, params_from_iter};

use super::{Filter, Reports, Window, count, page_values};

impl Reports {
  /// The failed transfers of one direction, by when they ended.
  #[tracing::instrument(level = "debug", name = "report_exceptions", skip_all)]
  pub async fn exceptions(
    &self,
    window: Window,
    query: ExceptionsQuery,
  ) -> Result<Page<TransferExceptionDetail>, DbError> {
    let filter = Filter::default()
      .ended_in(window)
      .states(&FAILED)
      .direction(Some(query.direction))
      .username(query.username.as_deref())
      .exception(query.exception.as_deref());
    let order = match query.order {
      SortOrder::Asc => "ASC",
      SortOrder::Desc => "DESC",
    };
    let clause = filter.clause();
    let sql = format!(
      "SELECT Id, Username, Direction, Filename, Size, State, RequestedAt, EnqueuedAt, \
       StartedAt, EndedAt, BytesTransferred, AverageSpeed, Exception FROM Transfers{clause} \
       ORDER BY EndedAt {order}, Id {order} LIMIT ? OFFSET ?"
    );
    let paging = page_values(query.limit, query.offset);
    self
      .db
      .read(move |conn| {
        let total = count(
          conn,
          &format!("SELECT COUNT(*) FROM Transfers{clause}"),
          &filter.values,
        )?;
        let mut statement = conn.prepare(&sql)?;
        let items = statement
          .query_map(
            params_from_iter(filter.values.iter().chain(&paging)),
            detail,
          )?
          .collect::<rusqlite::Result<_>>()?;
        Ok(Page { items, total })
      })
      .await
  }

  /// The failed transfers of one direction counted by error message, most frequent first.
  #[tracing::instrument(level = "debug", name = "report_pareto", skip_all)]
  pub async fn pareto(
    &self,
    window: Window,
    query: ParetoQuery,
  ) -> Result<Page<ExceptionCount>, DbError> {
    let filter = Filter::default()
      .ended_in(window)
      .direction(Some(query.direction))
      .username(query.username.as_deref());
    self
      .db
      .read(move |conn| {
        let total = count(
          conn,
          &format!(
            "SELECT COUNT(*) FROM (SELECT 1 FROM Transfers WHERE {} GROUP BY Exception)",
            failed_conditions(&filter)
          ),
          &filter.values,
        )?;
        let items = pareto_rows(conn, &filter, query.limit, query.offset)?;
        Ok(Page { items, total })
      })
      .await
  }
}

/// The conditions of `filter` and the one that keeps failed transfers, joined.
fn failed_conditions(filter: &Filter) -> String {
  let mut conditions = filter.conditions.clone();
  conditions.push(FAILED.to_string());
  conditions.join(" AND ")
}

/// The failed transfers among those `filter` selects, counted by error message, most frequent
/// first and then by message.
pub(super) fn pareto_rows(
  conn: &Connection,
  filter: &Filter,
  limit: u32,
  offset: u64,
) -> rusqlite::Result<Vec<ExceptionCount>> {
  let sql = format!(
    "SELECT Exception, COUNT(*) AS Occurrences, COUNT(DISTINCT Username) FROM Transfers \
     WHERE {} GROUP BY Exception ORDER BY Occurrences DESC, Exception ASC LIMIT ? OFFSET ?",
    failed_conditions(filter)
  );
  let paging = page_values(limit, offset);
  let mut statement = conn.prepare(&sql)?;
  statement
    .query_map(
      params_from_iter(filter.values.iter().chain(&paging)),
      |row| {
        Ok(ExceptionCount {
          exception: row.get(0)?,
          count: row.get::<_, i64>(1)?.max(0).unsigned_abs(),
          distinct_users: row.get::<_, i64>(2)?.max(0).unsigned_abs(),
        })
      },
    )?
    .collect()
}

/// A failed transfer from a row of the exceptions query.
fn detail(row: &rusqlite::Row) -> rusqlite::Result<TransferExceptionDetail> {
  let time = |i: usize| -> rusqlite::Result<Option<chrono::DateTime<chrono::Utc>>> {
    row
      .get::<_, Option<String>>(i)?
      .as_deref()
      .map(db::read_timestamp)
      .transpose()
  };
  let required = |i: usize, name: &str| {
    time(i)?.ok_or_else(|| rusqlite::Error::InvalidColumnType(i, name.to_string(), Type::Null))
  };
  let id = row
    .get::<_, String>(0)?
    .parse()
    .map_err(|e: uuid::Error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, e.into()))?;
  let direction = direction_at(row, 2)?;
  Ok(TransferExceptionDetail {
    id,
    username: text_at(row, 1)?,
    direction,
    filename: text_at(row, 3)?,
    size: row.get::<_, i64>(4)?.max(0).unsigned_abs(),
    state: state_at(row, 5)?,
    requested_at: required(6, "RequestedAt")?,
    enqueued_at: time(7)?,
    started_at: time(8)?,
    ended_at: required(9, "EndedAt")?,
    bytes_transferred: row.get::<_, i64>(10)?.max(0).unsigned_abs(),
    average_speed: row.get(11)?,
    exception: row.get(12)?,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::reports::tests::{all, at, row};
  use api_types::transfers::TransferDirection::Download;
  use api_types::transfers::{TransferOutcome, TransferState};
  use reseek_transfer_records::fixtures::{insert, transfers};

  #[tokio::test]
  async fn failures_are_found_by_their_message() {
    let db = transfers().await;
    let failed = |state, minute, message: &str| {
      let mut r = row("a", Download, state, at(10, minute));
      r.exception = Some(message.to_string());
      r
    };
    insert(
      &db,
      vec![
        failed(
          TransferState::Completed(TransferOutcome::Errored),
          1,
          "Remote file not found: C:\\x",
        ),
        failed(
          TransferState::Completed(TransferOutcome::Rejected),
          2,
          "File not shared.",
        ),
      ],
    )
    .await;
    let reports = Reports::new(db);
    let query = ExceptionsQuery {
      direction: Download,
      since: None,
      before: None,
      username: None,
      exception: Some("File not shared.".into()),
      order: SortOrder::Asc,
      offset: 0,
      limit: 25,
    };
    let found = reports.exceptions(all(), query).await.unwrap().items;
    assert_eq!(found.len(), 1);
    assert_eq!(serde_json::to_value(found[0].state).unwrap(), "rejected");
  }
}
