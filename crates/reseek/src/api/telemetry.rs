//! The telemetry routes: the metrics registry as JSON or Prometheus text, and the reports over
//! the transfer history the dashboard draws. Every route takes the ReadOnly role.
//!
//! A report counts transfers by when they ended, from `since`, included, to `before`,
//! excluded. The API fills either in where it is left out, as each route says, and refuses a
//! window that does not end after it starts.

use std::collections::BTreeMap;
use std::num::NonZeroU32;

use api_types::Page;
use api_types::reports::{
  DirectionSummaries, DirectoriesQuery, DirectoryCount, FailureCount, FailureCountsQuery,
  FailuresQuery, HistogramQuery, LeaderboardEntry, LeaderboardQuery, SummaryQuery, SummaryReport,
  TransferFailure, UserReport, UserReportQuery,
};
use api_types::telemetry::{PrometheusMetric, TransferMetrics};
use api_types::users::UsernameQuery;
use axum::extract::State;
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Days, Utc};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, NamedUser, Query};
use super::validate;
use crate::app::AppState;
use crate::db;
use crate::http::auth::{AnyRole, Authorized};
use reseek_core::error::ServiceError;
use reseek_telemetry::reports::{GENESIS, Width, genesis};

/// The most buckets the `buckets` parameter takes.
const BUCKETS_MAX: u32 = 1000;

/// The buckets a histogram has when neither `buckets` nor `interval` is given.
const BUCKETS_DEFAULT: NonZeroU32 = NonZeroU32::new(100).expect("100 is not zero");

/// The telemetry routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(metrics))
    .routes(routes!(kpis))
    .routes(routes!(transfers))
    .routes(routes!(summary))
    .routes(routes!(histogram))
    .routes(routes!(leaderboard))
    .routes(routes!(failures))
    .routes(routes!(failure_counts))
    .routes(routes!(directories))
    .routes(routes!(user))
}

fn week_ago() -> DateTime<Utc> {
  Utc::now() - Days::new(7)
}

/// Refuses a window that does not end after it starts.
fn window(since: Option<DateTime<Utc>>, before: Option<DateTime<Utc>>) -> Result<(), ServiceError> {
  match (since, before) {
    (Some(since), Some(before)) if since >= before => Err(ServiceError::bad_request(
      "The value of before must be later than since",
    )),
    _ => Ok(()),
  }
}

/// Whether a request's `Accept` prefers JSON to text: JSON is acceptable and weighed above
/// `text/plain`.
fn prefers_json(headers: &HeaderMap) -> bool {
  let Some(accept) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) else {
    return false;
  };
  let weight = |kind: &str, family: &str| {
    let mut best: Option<(u8, f32)> = None;
    for range in accept.split(',') {
      let mut parts = range.split(';');
      let media = parts.next().unwrap_or_default().trim().to_ascii_lowercase();
      let q = parts
        .filter_map(|p| p.trim().strip_prefix("q="))
        .find_map(|q| q.trim().parse::<f32>().ok())
        .unwrap_or(1.0);
      let specificity = if media == kind {
        2
      } else if media == format!("{family}/*") {
        1
      } else if media == "*/*" {
        0
      } else {
        continue;
      };
      if best.is_none_or(|(s, _)| specificity > s) {
        best = Some((specificity, q));
      }
    }
    best.map_or(0.0, |(_, q)| q)
  };
  let json = weight("application/json", "application");
  json > 0.0 && json > weight("text/plain", "text")
}

/// Every metric, as JSON keyed by family name when `Accept` prefers JSON, else as Prometheus
/// text.
#[utoipa::path(
  get, path = "/telemetry/metrics", tag = "telemetry",
  responses(
    (status = 200, content(
      (BTreeMap<String, PrometheusMetric> = "application/json"), (String = "text/plain")
    )),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn metrics(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  headers: HeaderMap,
) -> Result<Response, ApiError> {
  if prefers_json(&headers) {
    return app
      .services
      .reports
      .metrics()
      .await
      .map(|families| Json(families).into_response())
      .map_err(ApiError::from);
  }
  let text = app.services.reports.metrics_text().await?;
  Ok(
    (
      [(header::CONTENT_TYPE, crate::http::exposition::TEXT)],
      text,
    )
      .into_response(),
  )
}

/// The metric families a dashboard shows, keyed by name.
#[utoipa::path(
  get, path = "/telemetry/metrics/kpis", tag = "telemetry",
  responses(
    (status = 200, body = BTreeMap<String, PrometheusMetric>),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn kpis(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Result<Json<BTreeMap<String, PrometheusMetric>>, ApiError> {
  Ok(Json(app.services.reports.kpis().await?))
}

/// Both directions' transfer figures now: what is queued and in progress and how fast, as the
/// `metrics` topic pushes them, for a client that cannot follow the stream.
#[utoipa::path(
  operation_id = "transfer_figures",
  get, path = "/telemetry/transfers", tag = "telemetry",
  responses((status = 200, body = TransferMetrics), (status = 401, body = api_types::ErrorBody))
)]
async fn transfers(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<TransferMetrics> {
  Json(app.telemetry.metrics().transfers().figures())
}

/// Completed transfers by direction and outcome. The window is the last 7 days unless given.
#[utoipa::path(
  operation_id = "transfer_summary_report",
  get, path = "/telemetry/reports/transfers/summary", tag = "telemetry", params(SummaryQuery),
  responses(
    (status = 200, body = SummaryReport), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn summary(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<SummaryQuery>,
) -> Result<Json<SummaryReport>, ApiError> {
  query.since.get_or_insert_with(week_ago);
  query.before.get_or_insert_with(Utc::now);
  window(query.since, query.before)?;
  Ok(Json(app.services.reports.summary(query).await?))
}

/// Completed transfers by time bucket, direction and outcome, every bucket listed and keyed by
/// its start, which is a multiple of the bucket's length since the Unix epoch. The window is
/// the last 7 days unless given, in 100 buckets unless `buckets` or `interval` (minutes) says
/// otherwise. An `interval` that cuts the window into more than 100,000 buckets is refused. A
/// bucket's `averageSpeed` is its bytes over its transfers' time.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/histogram", tag = "telemetry", params(HistogramQuery),
  responses(
    (status = 200, body = BTreeMap<String, DirectionSummaries>),
    (status = 400, body = api_types::ErrorBody), (status = 401, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn histogram(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<HistogramQuery>,
) -> Result<Json<BTreeMap<String, DirectionSummaries>>, ApiError> {
  query.since.get_or_insert_with(week_ago);
  let end = *query.before.get_or_insert_with(Utc::now);
  window(query.since, query.before)?;
  if end < genesis() {
    return Err(
      ServiceError::bad_request(format!(
        "The value of before is earlier than the first release, {GENESIS}"
      ))
      .into(),
    );
  }
  let width = match (query.buckets, query.interval_minutes) {
    (Some(_), Some(_)) => {
      return Err(
        ServiceError::bad_request("Specify either intervalMinutes or buckets, not both").into(),
      );
    }
    (Some(buckets), None) => NonZeroU32::new(buckets)
      .filter(|b| b.get() <= BUCKETS_MAX)
      .map(Width::Buckets)
      .ok_or_else(|| {
        ServiceError::bad_request("Buckets must be between 1 and 1000, if specified")
      })?,
    (None, Some(minutes)) => NonZeroU32::new(minutes)
      .map(Width::Minutes)
      .ok_or_else(|| {
        ServiceError::bad_request("The value of intervalMinutes must be at least 1")
      })?,
    (None, None) => Width::Buckets(BUCKETS_DEFAULT),
  };
  Ok(Json(app.services.reports.histogram(query, width).await?))
}

/// Users ranked by their successful transfers in one direction. The window is everything
/// unless given.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/leaderboard", tag = "telemetry", params(LeaderboardQuery),
  responses(
    (status = 200, body = Page<LeaderboardEntry>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn leaderboard(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<LeaderboardQuery>,
) -> Result<Json<Page<LeaderboardEntry>>, ApiError> {
  query.since.get_or_insert_with(genesis);
  query.before.get_or_insert_with(Utc::now);
  window(query.since, query.before)?;
  validate::page_limit(query.limit)?;
  Ok(Json(app.services.reports.leaderboard(query).await?))
}

/// Transfers in one direction that failed, ordered by when they ended. The window is
/// unbounded unless given.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/failures", tag = "telemetry", params(FailuresQuery),
  responses(
    (status = 200, body = Page<TransferFailure>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn failures(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<FailuresQuery>,
) -> Result<Json<Page<TransferFailure>>, ApiError> {
  query.since.get_or_insert_with(db::earliest);
  query.before.get_or_insert_with(db::latest);
  window(query.since, query.before)?;
  validate::page_limit(query.limit)?;
  Ok(Json(app.services.reports.failures(query).await?))
}

/// Failed transfers in one direction counted by why they failed, most frequent first. The
/// window is unbounded unless given.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/failures/counts", tag = "telemetry",
  params(FailureCountsQuery),
  responses(
    (status = 200, body = Page<FailureCount>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn failure_counts(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<FailureCountsQuery>,
) -> Result<Json<Page<FailureCount>>, ApiError> {
  query.since.get_or_insert_with(db::earliest);
  query.before.get_or_insert_with(db::latest);
  window(query.since, query.before)?;
  validate::page_limit(query.limit)?;
  Ok(Json(app.services.reports.failure_counts(query).await?))
}

/// The directories other users downloaded most from us, by how many users did. The window is
/// everything unless given.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/directories", tag = "telemetry", params(DirectoriesQuery),
  responses(
    (status = 200, body = Page<DirectoryCount>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn directories(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(mut query): Query<DirectoriesQuery>,
) -> Result<Json<Page<DirectoryCount>>, ApiError> {
  query.since.get_or_insert_with(genesis);
  query.before.get_or_insert_with(db::latest);
  window(query.since, query.before)?;
  validate::page_limit(query.limit)?;
  Ok(Json(app.services.reports.directories(query).await?))
}

/// One user's transfers by direction: outcomes, totals and why they failed. The window is
/// everything unless given.
#[utoipa::path(
  get, path = "/telemetry/reports/transfers/users/{username}", tag = "telemetry",
  params(("username" = String, Path, description = "the user"), UsernameQuery, UserReportQuery),
  responses(
    (status = 200, body = UserReport), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn user(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
  Query(mut query): Query<UserReportQuery>,
) -> Result<Json<UserReport>, ApiError> {
  if username.trim().is_empty() {
    return Err(ServiceError::bad_request("Username is required").into());
  }
  query.since.get_or_insert_with(genesis);
  query.before.get_or_insert_with(Utc::now);
  window(query.since, query.before)?;
  Ok(Json(app.services.reports.user(&username, query).await?))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testing::{TRUSTED, app, request};

  #[tokio::test]
  async fn report_queries_are_checked_before_the_reports_run() {
    let app = app(TRUSTED, &[]).await;
    let reports = "/api/v0/telemetry/reports/transfers";
    let at = "2026-01-02T00:00:00Z";
    let cases = [
      (format!("{reports}/summary?since={at}&before={at}"), 400),
      (
        format!("{reports}/summary?since=2026-01-01T00:00:00&before=2026-01-02T00:00:00"),
        200,
      ),
      (format!("{reports}/summary?since=2026-01-01"), 400),
      (
        format!("{reports}/summary?since=2026-01-01T00:00:00Z&before={at}"),
        200,
      ),
      (format!("{reports}/histogram?intervalMinutes=0"), 400),
      (format!("{reports}/histogram?buckets=1001"), 400),
      (format!("{reports}/histogram?buckets=1000"), 200),
      (
        format!("{reports}/histogram?buckets=5&intervalMinutes=60"),
        400,
      ),
      (
        format!("{reports}/histogram?before=2020-12-30T06:21:59Z&since=2020-01-01T00:00:00Z"),
        400,
      ),
      (
        format!("{reports}/leaderboard?direction=upload&limit=0"),
        400,
      ),
      (format!("{reports}/failures?direction=upload&limit=0"), 400),
      (
        format!("{reports}/failures/counts?direction=upload&limit=0"),
        400,
      ),
      (format!("{reports}/directories?limit=0"), 400),
      (format!("{reports}/users/%20"), 400),
      (format!("{reports}/users/alice"), 200),
    ];
    for (uri, status) in cases {
      assert_eq!(
        app.send(request("GET", &uri, None)).await.status,
        status,
        "{uri}"
      );
    }
    let unbounded = app
      .send(request("GET", &format!("{reports}/histogram"), None))
      .await;
    assert_eq!(unbounded.status, 200);
    let buckets = unbounded.json().as_object().unwrap().len();
    assert!(
      (100..=101).contains(&buckets),
      "100 buckets when neither is given: {buckets}"
    );
  }

  #[test]
  fn json_is_chosen_only_when_weighed_above_text() {
    let accept = |value: &'static str| {
      let mut headers = HeaderMap::new();
      headers.insert(header::ACCEPT, value.parse().unwrap());
      headers
    };
    assert!(prefers_json(&accept("application/json")));
    assert!(prefers_json(&accept("text/plain;q=0.5, application/json")));
    assert!(prefers_json(&accept("application/*, text/plain;q=0.9")));
    assert!(
      !prefers_json(&accept("application/json, text/plain")),
      "a tie stays text"
    );
    assert!(!prefers_json(&accept("*/*")));
    assert!(!prefers_json(&accept("application/json;q=0")));
    assert!(!prefers_json(&HeaderMap::new()));
  }
}
