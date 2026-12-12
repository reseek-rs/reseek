//! Taking transfers out of the listings. The rows stay for the reports. Every removing
//! statement goes through [`returned`], which reads each row it took with its job, and its
//! caller tells of them: the downloads engine pushes each and brings their jobs in step, the
//! uploads engine and the retention sweep push them with [`push`].

use api_types::live::LiveFrame;
use api_types::transfers::{TransferDirection, TransferRemoved};
use chrono::Utc;
use reseek_core::live::Live;
use reseek_shares::db::{Database, DbError, timestamp};
use rusqlite::{Connection, params};
use tracing::info;
use uuid::Uuid;

use super::categories::COMPLETED;
use super::{Record, direction_text};

/// A transfer taken out of the listings.
#[derive(Clone, Debug, PartialEq)]
pub struct Removed {
  /// the transfer's id
  pub id: Uuid,
  /// its peer
  pub username: String,
  /// the download job a download was in
  pub job: Option<Uuid>,
}

/// What a removing statement returns, `RETURNING` these, read by [`returned`].
const TAKEN: &str = "RETURNING Id, Username, JobId";

/// Runs the removing statement `sql`, which ends with [`TAKEN`], and reads the rows it took.
fn returned(
  conn: &Connection,
  sql: &str,
  params: impl rusqlite::Params,
) -> rusqlite::Result<Vec<Removed>> {
  let uuid = |i: usize, text: String| {
    text.parse::<Uuid>().map_err(|e| {
      rusqlite::Error::FromSqlConversionFailure(i, rusqlite::types::Type::Text, e.into())
    })
  };
  let mut statement = conn.prepare(sql)?;
  let rows = statement.query_map(params, |row| {
    Ok(Removed {
      id: uuid(0, row.get(0)?)?,
      username: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
      job: row
        .get::<_, Option<String>>(2)?
        .map(|job| uuid(2, job))
        .transpose()?,
    })
  })?;
  rows.collect()
}

/// Removes the transfer `id` of `direction` if it has completed and is not removed already;
/// returns it when it was.
pub fn remove_one(
  conn: &Connection,
  direction: TransferDirection,
  id: Uuid,
) -> rusqlite::Result<Option<Removed>> {
  let removed = returned(
    conn,
    &format!(
      "UPDATE Transfers SET Removed = 1, RemovedAt = ?3 WHERE Id = ?1 AND Direction = ?2 \
       AND Removed = 0 AND {COMPLETED} {TAKEN}"
    ),
    params![
      id.to_string(),
      direction_text(direction),
      timestamp(Utc::now())
    ],
  )?;
  Ok(removed.into_iter().next())
}

/// [`remove_one`] in `db`.
pub async fn remove(
  db: &Database,
  direction: TransferDirection,
  id: Uuid,
) -> Result<Option<Removed>, DbError> {
  db.write(move |conn| remove_one(conn, direction, id)).await
}

/// Removes the transfer `id` of `direction` and `username` whose row cannot be read, as `error`
/// says, whatever state it holds, for a cancel with removal of it: no task runs one, since a
/// task's record is read or written before anything else. Returns none when there is no such
/// row.
pub async fn remove_unreadable(
  db: &Database,
  direction: TransferDirection,
  username: &str,
  id: Uuid,
  error: &rusqlite::Error,
) -> Result<Vec<Removed>, DbError> {
  let name = username.to_string();
  let removed = db
    .write(move |conn| {
      returned(
        conn,
        &format!(
          "UPDATE Transfers SET Removed = 1, RemovedAt = ?4 WHERE Id = ?1 AND Direction = ?2 \
         AND Username = ?3 AND Removed = 0 {TAKEN}"
        ),
        params![
          id.to_string(),
          direction_text(direction),
          name,
          timestamp(Utc::now())
        ],
      )
    })
    .await?;
  if !removed.is_empty() {
    info!(%id, username, ?direction, %error, "transfer that cannot be read removed");
  }
  Ok(removed)
}

/// Removes every completed transfer of `direction` with `username` that is not removed already.
pub async fn remove_finished_of(
  db: &Database,
  direction: TransferDirection,
  username: &str,
) -> Result<Vec<Removed>, DbError> {
  let name = username.to_string();
  db.write(move |conn| {
    returned(
      conn,
      &format!(
        "UPDATE Transfers SET Removed = 1, RemovedAt = ?3 WHERE Direction = ?1 \
         AND Username = ?2 AND Removed = 0 AND {COMPLETED} {TAKEN}"
      ),
      params![direction_text(direction), name, timestamp(Utc::now())],
    )
  })
  .await
}

/// Removes every completed transfer of `direction` that is not removed already.
pub async fn remove_completed(
  db: &Database,
  direction: TransferDirection,
) -> Result<Vec<Removed>, DbError> {
  db.write(move |conn| {
    returned(
      conn,
      &format!(
        "UPDATE Transfers SET Removed = 1, RemovedAt = ?2 WHERE Direction = ?1 \
         AND Removed = 0 AND {COMPLETED} {TAKEN}"
      ),
      params![direction_text(direction), timestamp(Utc::now())],
    )
  })
  .await
}

/// Removes the transfers of `direction` that match `condition`, a condition on `Transfers`
/// with one parameter, `?1`, bound to `value`; for the retention sweep.
pub fn remove_where(
  conn: &Connection,
  direction: TransferDirection,
  condition: &str,
  value: &str,
) -> rusqlite::Result<Vec<Removed>> {
  returned(
    conn,
    &format!(
      "UPDATE Transfers SET Removed = 1, RemovedAt = ?3 WHERE Direction = ?2 AND Removed = 0 \
       AND ({condition}) {TAKEN}"
    ),
    params![value, direction_text(direction), timestamp(Utc::now())],
  )
}

/// Takes the records of `record`'s file, peer and direction other than `record` out of the
/// listings, for the new record that supersedes them.
pub fn supersede(conn: &Connection, record: &Record) -> rusqlite::Result<Vec<Removed>> {
  returned(
    conn,
    &format!(
      "UPDATE Transfers SET Removed = 1, RemovedAt = ?5 WHERE Username = ?1 AND Direction = ?2 \
       AND Filename = ?3 AND Id != ?4 AND Removed = 0 {TAKEN}"
    ),
    params![
      record.username,
      direction_text(record.direction),
      record.filename,
      record.id.to_string(),
      timestamp(Utc::now()),
    ],
  )
}

/// Pushes `removed` to the event stream, one frame each.
pub fn push(live: &Live, direction: TransferDirection, removed: &[Removed]) {
  for taken in removed {
    live.publish(LiveFrame::TransfersRemoved(TransferRemoved {
      id: taken.id,
      username: taken.username.clone(),
      direction,
    }));
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::fixtures::{Row, insert, transfers};
  use api_types::transfers::{TransferOutcome, TransferStates};

  #[tokio::test]
  async fn only_completed_transfers_of_the_direction_are_removed() {
    let db = transfers().await;
    let done = Row::new(
      "alice",
      TransferDirection::Download,
      TransferStates::Completed(TransferOutcome::Succeeded),
    );
    let running = Row::new(
      "alice",
      TransferDirection::Download,
      TransferStates::InProgress,
    );
    let upload = Row::new(
      "bob",
      TransferDirection::Upload,
      TransferStates::Completed(TransferOutcome::Succeeded),
    );
    insert(&db, vec![done.clone(), running.clone(), upload.clone()]).await;
    let download = TransferDirection::Download;
    assert!(remove(&db, download, running.id).await.unwrap().is_none());
    assert!(remove(&db, download, upload.id).await.unwrap().is_none());
    assert!(remove(&db, download, done.id).await.unwrap().is_some());
    assert!(
      remove(&db, download, done.id).await.unwrap().is_none(),
      "once"
    );
    insert(
      &db,
      vec![Row::new(
        "carol",
        TransferDirection::Download,
        TransferStates::Completed(TransferOutcome::Cancelled),
      )],
    )
    .await;
    let removed = remove_completed(&db, download).await.unwrap();
    let names: Vec<&str> = removed.iter().map(|r| r.username.as_str()).collect();
    assert_eq!(names, ["carol"]);
  }
}
