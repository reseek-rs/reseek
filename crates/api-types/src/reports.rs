//! Reports: aggregations over the transfer history for the dashboard, with the query of each
//! report call.
//!
//! Every report counts transfers by when they ended. A transfer removed from the transfer list
//! still counts.

use std::borrow::Cow;
use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::transfers::{SortOrder, TransferDirection, TransferOutcome, TransferState};

/// Aggregate figures over a set of finished transfers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferSummary {
  /// the summed size of the files in bytes
  pub total_bytes: u64,
  /// how many transfers
  pub count: u64,
  /// how many distinct users they were with
  pub distinct_users: u64,
  /// in a histogram bucket, the bytes moved divided by the seconds spent moving them; in the
  /// other reports, the mean of each transfer's own average speed; in bytes per second
  pub average_speed: f64,
  /// the mean time from enqueued to started, in seconds
  pub average_wait_seconds: f64,
  /// the mean time from started to ended, in seconds
  pub average_duration_seconds: f64,
}

/// The per-outcome figures of both directions. Both keys are always present; an outcome
/// appears only when a transfer ended with it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct DirectionSummaries {
  /// downloads by outcome
  pub download: BTreeMap<TransferOutcome, TransferSummary>,
  /// uploads by outcome
  pub upload: BTreeMap<TransferOutcome, TransferSummary>,
}

/// The answer to `GET /telemetry/reports/transfers/summary`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SummaryReport {
  /// the per-outcome figures of both directions
  #[serde(flatten)]
  pub directions: DirectionSummaries,
  /// how many distinct users we transferred with successfully, in either direction
  pub distinct_users: u64,
}

/// A user's figures, a row of `GET /telemetry/reports/transfers/leaderboard`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LeaderboardEntry {
  /// the user
  pub username: String,
  /// their successful transfers; `distinctUsers` is always 1
  #[serde(flatten)]
  pub summary: TransferSummary,
}

/// A failed transfer, a row of `GET /telemetry/reports/transfers/failures`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferFailure {
  /// the transfer's id
  pub id: Uuid,
  /// the user it was with
  pub username: String,
  /// which way it went
  pub direction: TransferDirection,
  /// the remote filename
  pub filename: String,
  /// the file's size in bytes
  pub size: u64,
  /// the final state
  pub state: TransferState,
  /// when it was requested
  pub requested_at: DateTime<Utc>,
  /// when it was queued, null when it never was
  pub enqueued_at: Option<DateTime<Utc>>,
  /// when bytes started to flow, null when they never did
  pub started_at: Option<DateTime<Utc>>,
  /// when it ended
  pub ended_at: DateTime<Utc>,
  /// how many bytes were moved
  pub bytes_transferred: u64,
  /// its average speed in bytes per second
  pub average_speed: f64,
  /// the error message without its error type, null when none was recorded
  #[schema(example = "File not shared.")]
  pub error: Option<String>,
}

/// How often one error message occurred, a row of
/// `GET /telemetry/reports/transfers/failures/counts` and of a user report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FailureCount {
  /// the error message without its error type, null for failures without one
  #[schema(example = "File not shared.")]
  pub error: Option<String>,
  /// how many failed transfers had it
  pub count: u64,
  /// how many distinct users they were with
  pub distinct_users: u64,
}

/// How often files of one shared directory were uploaded, a row of
/// `GET /telemetry/reports/transfers/directories`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryCount {
  /// the remote directory, the filename without its last segment; empty for a file without
  /// a directory
  #[schema(example = "@@share\\Artist\\Album")]
  pub directory: String,
  /// how many successful uploads came from it
  pub count: u64,
  /// how many distinct users they went to
  pub distinct_users: u64,
}

/// The answer to `GET /telemetry/reports/transfers/users/{username}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct UserReport {
  /// downloads from the user
  pub download: UserDirectionReport,
  /// uploads to the user
  pub upload: UserDirectionReport,
}

/// One direction of a user report.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDirectionReport {
  /// the figures by outcome
  pub summary: BTreeMap<TransferOutcome, TransferSummary>,
  /// the outcome counts
  pub statistics: UserTransferStatistics,
  /// the most frequent error messages, at most 25
  pub failures: Vec<FailureCount>,
}

/// Outcome counts of one direction of a user report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserTransferStatistics {
  /// every finished transfer
  pub total: u64,
  /// the ones that succeeded
  pub succeeded: u64,
  /// the ones that errored, timed out, were rejected or aborted
  pub failed: u64,
  /// the ones canceled
  pub canceled: u64,
}

/// The column a leaderboard is ordered by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LeaderboardSort {
  /// the number of transfers
  #[default]
  Count,
  /// the bytes moved
  TotalBytes,
  /// the mean speed
  AverageSpeed,
}

/// Reads an RFC 3339 time and converts it to UTC; a time written without an offset is taken
/// as UTC.
fn report_time<'de, D: Deserializer<'de>>(
  deserializer: D,
) -> Result<Option<DateTime<Utc>>, D::Error> {
  let text = <Cow<'de, str>>::deserialize(deserializer)?;
  if let Ok(time) = DateTime::parse_from_rfc3339(&text) {
    return Ok(Some(time.with_timezone(&Utc)));
  }
  NaiveDateTime::parse_from_str(&text, "%Y-%m-%dT%H:%M:%S%.f")
    .map(|naive| Some(naive.and_utc()))
    .map_err(|e| serde::de::Error::custom(format!("not an RFC 3339 time: {e}")))
}

fn descending() -> SortOrder {
  SortOrder::Desc
}

/// The query of `GET /telemetry/reports/transfers/summary`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SummaryQuery {
  /// the start of the window, included, seven days ago when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, now when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// only this direction, both when left out
  #[serde(default)]
  pub direction: Option<TransferDirection>,
  /// only transfers with this user
  #[serde(default)]
  pub username: Option<String>,
}

/// The query of `GET /telemetry/reports/transfers/histogram`, which answers with the per-outcome
/// figures of both directions for each bucket, keyed by the bucket's start. Give `buckets` or
/// `interval`, not both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct HistogramQuery {
  /// the start of the window, included, seven days ago when left out; a start before the first
  /// release means the oldest transfer
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, now when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// how many buckets to divide the window into, from 1 to 1000. 100 when neither this nor
  /// `intervalMinutes` is given
  #[serde(default)]
  #[param(minimum = 1, maximum = 1000)]
  pub buckets: Option<u32>,
  /// the width of a bucket in minutes, at least 1. Refused when it cuts the window into more
  /// than 100,000 buckets
  #[serde(default)]
  #[param(minimum = 1)]
  pub interval_minutes: Option<u32>,
  /// only this direction, both when left out
  #[serde(default)]
  pub direction: Option<TransferDirection>,
  /// only transfers with this user
  #[serde(default)]
  pub username: Option<String>,
}

/// The query of `GET /telemetry/reports/transfers/leaderboard`, which ranks users by their
/// successful transfers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct LeaderboardQuery {
  /// the direction to rank
  pub direction: TransferDirection,
  /// the start of the window, included, the first release when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, now when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// the column to rank by, `count` when left out
  #[serde(default)]
  pub sort: LeaderboardSort,
  /// which way it is ranked, `desc` when left out
  #[serde(default = "descending")]
  pub order: SortOrder,
  /// how many rows to skip, 0 when left out
  #[serde(default)]
  pub offset: u64,
  /// how many rows the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /telemetry/reports/transfers/failures`, which lists failed transfers by
/// when they ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct FailuresQuery {
  /// the direction to list
  pub direction: TransferDirection,
  /// the start of the window, included, unbounded when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, unbounded when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// only transfers with this user
  #[serde(default)]
  pub username: Option<String>,
  /// only transfers that failed with exactly this error message
  #[serde(default)]
  pub error: Option<String>,
  /// which way they are listed by end time, `desc` when left out
  #[serde(default = "descending")]
  pub order: SortOrder,
  /// how many rows to skip, 0 when left out
  #[serde(default)]
  pub offset: u64,
  /// how many rows the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /telemetry/reports/transfers/failures/counts`, which counts failed
/// transfers by error message, most frequent first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct FailureCountsQuery {
  /// the direction to count
  pub direction: TransferDirection,
  /// the start of the window, included, unbounded when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, unbounded when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// only transfers with this user
  #[serde(default)]
  pub username: Option<String>,
  /// how many rows to skip, 0 when left out
  #[serde(default)]
  pub offset: u64,
  /// how many rows the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /telemetry/reports/transfers/directories`, which ranks our shared
/// directories by how many users downloaded from them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct DirectoriesQuery {
  /// the start of the window, included, the first release when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, unbounded when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
  /// only uploads to this user
  #[serde(default)]
  pub username: Option<String>,
  /// how many rows to skip, 0 when left out
  #[serde(default)]
  pub offset: u64,
  /// how many rows the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /telemetry/reports/transfers/users/{username}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UserReportQuery {
  /// the start of the window, included, the first release when left out
  #[serde(default, deserialize_with = "report_time")]
  pub since: Option<DateTime<Utc>>,
  /// the end of the window, excluded, now when left out
  #[serde(default, deserialize_with = "report_time")]
  pub before: Option<DateTime<Utc>>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn leaderboard_query_takes_its_sort_and_defaults() {
    let query: LeaderboardQuery =
      serde_json::from_str(r#"{"direction":"upload","sort":"totalBytes","order":"asc"}"#).unwrap();
    assert_eq!(query.direction, TransferDirection::Upload);
    assert_eq!(query.sort, LeaderboardSort::TotalBytes);
    assert_eq!(query.order, SortOrder::Asc);
    assert_eq!(query.limit, crate::paging::LIMIT);
    let defaults: LeaderboardQuery = serde_json::from_str(r#"{"direction":"download"}"#).unwrap();
    assert_eq!(defaults.sort, LeaderboardSort::Count);
    assert_eq!(defaults.order, SortOrder::Desc);
    assert!(serde_json::from_str::<LeaderboardQuery>(r#"{"direction":"sideways"}"#).is_err());
    assert!(serde_json::from_str::<LeaderboardQuery>(r#"{"direction":"Upload"}"#).is_err());
    assert!(serde_json::from_str::<LeaderboardQuery>("{}").is_err());
  }

  #[test]
  fn report_times_take_an_offset_or_none_as_utc() {
    let read = |text: &str| -> Option<DateTime<Utc>> {
      serde_json::from_value::<SummaryQuery>(serde_json::json!({ "since": text }))
        .unwrap()
        .since
    };
    let utc: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    assert_eq!(read("2026-01-01T00:00:00Z"), Some(utc));
    assert_eq!(read("2026-01-01T02:00:00+02:00"), Some(utc));
    assert_eq!(read("2026-01-01T00:00:00"), Some(utc), "naive is UTC");
    assert_eq!(
      read("2026-01-01T00:00:00.5").map(|t| t.timestamp_subsec_millis()),
      Some(500)
    );
    assert!(serde_json::from_value::<SummaryQuery>(serde_json::json!({ "since": "abc" })).is_err());
  }
}
