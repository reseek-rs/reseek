//! Transfers: the database every download and upload is recorded in, reading a record back as
//! the API shows it, and what both directions share: writing records, the listings, removal and
//! retention. The engines are [`downloads`] and [`uploads`]; [`service::Transfers`] answers
//! the API with both.

pub mod bucket;
pub mod categories;
pub mod cleanup;
pub mod downloads;
#[cfg(test)]
pub mod fixtures;
pub mod listing;
pub mod prune;
pub mod record;
pub mod removal;
pub mod service;
pub mod shown;
pub mod speed;
pub mod state;
pub mod store;
pub mod uploads;

use std::time::Duration;

use api_types::transfers::TransferDirection;
use reseek_shares::LogLimiter;
use rusqlite::Row;
use rusqlite::types::Type;
use tracing::warn;

use crate::db::{self, Database, DbError, Location, Schema};
pub use record::{ASKED_ORDER, COLUMNS, NEWEST_FIRST, Record, transfer};

/// `transfers.db`: the `Transfers` table, each transfer's state history, and which speed limits
/// are in force.
pub static SCHEMA: Schema = db::schema!(
  "transfers",
  [
    "0001_initial",
    "0002_queue_position",
    "0003_folder",
    "0004_state_lost",
    "0005_waiting_for_user"
  ]
);

/// How long the tasks of running transfers get to end at shutdown; what they leave unfinished
/// is ended after.
const STOPPING: Duration = Duration::from_secs(5);

/// Why a transfer canceled because its user was blocked ended.
const BLOCKED: &str = "Blocked";

/// Why a canceled transfer ended, whether or not its task was running.
const CANCELED: &str = "the operation was canceled";

/// How often a transfer's progress is written and pushed at most.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How long a canceled download is remembered, cleared from the list or not: its user's offer
/// of the file unasked is refused meanwhile, and the purge of removed transfers keeps its row.
pub const CANCEL_REMEMBERED: Duration = Duration::from_secs(24 * 3600);

/// How far back the upload limits count a user's uploads, by when each started: the longest of
/// their windows. The purge of removed transfers keeps the uploads started since.
pub const UPLOADS_COUNTED: Duration = Duration::from_secs(7 * 24 * 3600);

/// Opens `transfers.db` in `location`.
pub async fn open(location: &Location) -> Result<Database, DbError> {
  Database::open(&SCHEMA, location).await
}

/// A direction as the database stores it.
pub fn direction_text(direction: TransferDirection) -> &'static str {
  match direction {
    TransferDirection::Download => "Download",
    TransferDirection::Upload => "Upload",
  }
}

/// The text in the nullable column `i` of `row`, such as `Username` or `Filename`, empty for
/// NULL: the transfer engines always write them, so a NULL is a row from elsewhere and reads
/// as no name.
pub fn text_at(row: &Row, i: usize) -> rusqlite::Result<String> {
  Ok(row.get::<_, Option<String>>(i)?.unwrap_or_default())
}

/// Rows left out of reads for a value that cannot be read, which every listing repeats.
static UNREADABLE: LogLimiter = LogLimiter::new();

/// What `read` makes of `row`, or none for a row holding a value no build of the daemon writes,
/// such as a state it does not know, so one such row does not fail a read of many. The row is
/// logged by its id and peer, which a cancel with removal of it takes out of the listings.
pub fn readable<T>(
  row: &Row,
  read: impl FnOnce(&Row) -> rusqlite::Result<T>,
) -> rusqlite::Result<Option<T>> {
  match read(row) {
    Ok(value) => Ok(Some(value)),
    Err(e) if unreadable(&e) => {
      if let Some(suppressed) = UNREADABLE.allow() {
        // the id and peer are named when the read selected them
        let id = row.get::<_, String>("Id").ok();
        let username = row.get::<_, Option<String>>("Username").ok().flatten();
        warn!(?id, ?username, error = %e, suppressed, "transfer that cannot be read left out");
      }
      Ok(None)
    }
    Err(e) => Err(e),
  }
}

/// Whether `error` is a value of a row that cannot be read as a transfer, rather than a
/// failure of the database.
pub fn unreadable(error: &rusqlite::Error) -> bool {
  matches!(
    error,
    rusqlite::Error::FromSqlConversionFailure(..)
      | rusqlite::Error::InvalidColumnType(..)
      | rusqlite::Error::IntegralValueOutOfRange(..)
  )
}

/// The direction in the column `i` of `row`, as [`direction_text`] wrote it.
pub fn direction_at(row: &Row, i: usize) -> rusqlite::Result<TransferDirection> {
  match row.get_ref(i)?.as_str()? {
    "Download" => Ok(TransferDirection::Download),
    "Upload" => Ok(TransferDirection::Upload),
    other => Err(rusqlite::Error::FromSqlConversionFailure(
      i,
      Type::Text,
      format!("{other} is no direction").into(),
    )),
  }
}
