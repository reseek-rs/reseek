//! The service the API asks for the metrics and the reports over the transfer history.

use std::collections::BTreeMap;

use api_types::Page;
use api_types::reports::{
  DirectionSummaries, DirectoriesQuery, DirectoryCount, FailureCount, FailureCountsQuery,
  FailuresQuery, HistogramQuery, LeaderboardEntry, LeaderboardQuery, SummaryQuery, SummaryReport,
  TransferFailure, UserReport,
};
use api_types::telemetry::PrometheusMetric;
use async_trait::async_trait;
use reseek_core::error::ServiceError;

use crate::reports::{Width, Window};

const DOMAIN: &str = "reports";

/// The metrics and the transfer reports, each report over the window the API filled in and
/// checked.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait ReportService: Send + Sync {
  /// Every metric family, by name.
  async fn metrics(&self) -> Result<BTreeMap<String, PrometheusMetric>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The metrics in the Prometheus text format.
  async fn metrics_text(&self) -> Result<String, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The metric families a dashboard shows, by name.
  async fn kpis(&self) -> Result<BTreeMap<String, PrometheusMetric>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Completed transfers by direction and outcome.
  async fn summary(
    &self,
    window: Window,
    query: SummaryQuery,
  ) -> Result<SummaryReport, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Completed transfers by time bucket, direction and outcome, keyed by each bucket's start.
  async fn histogram(
    &self,
    window: Window,
    width: Width,
    query: HistogramQuery,
  ) -> Result<BTreeMap<String, DirectionSummaries>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Users ranked by their successful transfers.
  async fn leaderboard(
    &self,
    window: Window,
    query: LeaderboardQuery,
  ) -> Result<Page<LeaderboardEntry>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Transfers that failed, with why.
  async fn failures(
    &self,
    window: Window,
    query: FailuresQuery,
  ) -> Result<Page<TransferFailure>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Failed transfers counted by why, most frequent first.
  async fn failure_counts(
    &self,
    window: Window,
    query: FailureCountsQuery,
  ) -> Result<Page<FailureCount>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The directories other users downloaded most from us.
  async fn directories(
    &self,
    window: Window,
    query: DirectoriesQuery,
  ) -> Result<Page<DirectoryCount>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// One user's transfers by direction: outcomes, totals and failures.
  async fn user(&self, username: &str, window: Window) -> Result<UserReport, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
