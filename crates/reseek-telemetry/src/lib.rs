//! Telemetry: the metrics the daemon keeps and reads from the system, written out as Prometheus
//! text or JSON for the daemon to serve, and the reports over the transfer history.

#![warn(missing_docs)]

pub mod catalog;
pub mod derived;
pub mod registry;
pub mod reports;
mod service;
mod system;
pub mod transfers;

pub use service::ReportService;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use api_types::Page;
use api_types::reports::{
  DirectionSummaries, DirectoriesQuery, DirectoryCount, ExceptionCount, ExceptionsQuery,
  HistogramQuery, LeaderboardEntry, LeaderboardQuery, ParetoQuery, SummaryQuery, SummaryReport,
  TransferExceptionDetail, UserReport, UserReportQuery,
};
use api_types::telemetry::PrometheusMetric;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use reseek_core::error::ServiceError;
use reseek_shares::db::Database;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, error, info_span};

use catalog::Catalog;
use registry::Family;
use reports::{HistogramError, Reports, Width, Window};
use system::SystemProbe;

/// How long a per-minute count runs before it is published.
const MINUTE: Duration = Duration::from_secs(60);

/// The metrics and the reports.
pub struct Telemetry {
  catalog: Catalog,
  system: Arc<SystemProbe>,
  reports: Reports,
}

impl Telemetry {
  /// Every metric registered at zero, the reports over `transfers`, and the clock that ends
  /// each minute of the per-minute counts until `shutdown`.
  pub fn new(transfers: Database, shutdown: CancellationToken) -> Arc<Self> {
    let telemetry = Arc::new(Self {
      catalog: Catalog::default(),
      system: Arc::new(SystemProbe::default()),
      reports: Reports::new(transfers),
    });
    let clock = telemetry.clone();
    tokio::spawn(
      async move {
        let mut every = tokio::time::interval_at(tokio::time::Instant::now() + MINUTE, MINUTE);
        loop {
          tokio::select! {
            () = shutdown.cancelled() => return,
            _ = every.tick() => clock.catalog.elapse_minute(),
          }
        }
      }
      .instrument(info_span!("metrics_clock")),
    );
    telemetry
  }

  /// The metrics the engines update.
  pub fn metrics(&self) -> &Catalog {
    &self.catalog
  }

  /// The memory this process holds in RAM, in bytes, when the system says.
  pub async fn resident_memory(&self) -> Option<u64> {
    let system = self.system.clone();
    match tokio::task::spawn_blocking(move || system.resident_memory()).await {
      Ok(memory) => memory,
      Err(e) => {
        error!(error = %e, "the process's memory not read");
        None
      }
    }
  }

  /// Every family: the daemon's own, then those read from the system.
  async fn families(&self) -> Result<Vec<Family>, ServiceError> {
    let mut families = self.catalog.registry.families();
    let system = self.system.clone();
    let read = tokio::task::spawn_blocking(move || system.families())
      .await
      .map_err(|e| {
        error!(error = %e, "system metrics not read");
        ServiceError::internal(e).logged()
      })?;
    families.extend(read);
    Ok(families)
  }
}

/// The time since `started`, in milliseconds, the unit latencies are kept in.
pub fn millis(started: std::time::Instant) -> f64 {
  started.elapsed().as_secs_f64() * 1000.0
}

/// Whether a family is one a dashboard shows: the daemon's own, the process's, and the host's
/// except its processor times.
fn is_kpi(name: &str) -> bool {
  name.starts_with("reseek_")
    || name.starts_with("process_")
    || (name.starts_with("node_") && !name.starts_with("node_cpu"))
}

/// The window the API filled into a query.
fn window(
  since: Option<DateTime<Utc>>,
  before: Option<DateTime<Utc>>,
) -> Result<Window, ServiceError> {
  match (since, before) {
    (Some(since), Some(before)) => Ok(Window { since, before }),
    _ => Err(ServiceError::internal(
      "a report was asked for with its window left open",
    )),
  }
}

/// A failed report as the API answers it, logged with the report and its window.
fn failed(
  report: &str,
  since: Option<DateTime<Utc>>,
  before: Option<DateTime<Utc>>,
  e: impl std::fmt::Display,
) -> ServiceError {
  error!(
    report,
    since = ?since,
    before = ?before,
    error = %e,
    "Error fetching report"
  );
  ServiceError::internal(e).logged()
}

#[async_trait]
impl ReportService for Telemetry {
  async fn metrics(&self) -> Result<BTreeMap<String, PrometheusMetric>, ServiceError> {
    Ok(registry::json(self.families().await?))
  }

  async fn metrics_text(&self) -> Result<String, ServiceError> {
    Ok(registry::text(&self.families().await?))
  }

  async fn kpis(&self) -> Result<BTreeMap<String, PrometheusMetric>, ServiceError> {
    let families = self.families().await?;
    Ok(registry::json(
      families.into_iter().filter(|f| is_kpi(&f.name)).collect(),
    ))
  }

  async fn summary(&self, query: SummaryQuery) -> Result<SummaryReport, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .summary(window(since, before)?, query)
      .await
      .map_err(|e| failed("summary", since, before, e))
  }

  async fn histogram(
    &self,
    query: HistogramQuery,
    width: Width,
  ) -> Result<BTreeMap<String, DirectionSummaries>, ServiceError> {
    let (since, before) = (query.since, query.before);
    match self
      .reports
      .histogram(window(since, before)?, width, query)
      .await
    {
      Ok(histogram) => Ok(histogram),
      Err(e @ HistogramError::TooManyBuckets(_)) => Err(ServiceError::bad_request(e.to_string())),
      Err(HistogramError::Db(e)) => Err(failed("histogram", since, before, e)),
    }
  }

  async fn leaderboard(
    &self,
    query: LeaderboardQuery,
  ) -> Result<Page<LeaderboardEntry>, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .leaderboard(window(since, before)?, query)
      .await
      .map_err(|e| failed("leaderboard", since, before, e))
  }

  async fn exceptions(
    &self,
    query: ExceptionsQuery,
  ) -> Result<Page<TransferExceptionDetail>, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .exceptions(window(since, before)?, query)
      .await
      .map_err(|e| failed("exceptions", since, before, e))
  }

  async fn pareto(&self, query: ParetoQuery) -> Result<Page<ExceptionCount>, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .pareto(window(since, before)?, query)
      .await
      .map_err(|e| failed("exceptions pareto", since, before, e))
  }

  async fn directories(
    &self,
    query: DirectoriesQuery,
  ) -> Result<Page<DirectoryCount>, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .directories(window(since, before)?, query)
      .await
      .map_err(|e| failed("directories", since, before, e))
  }

  async fn user(&self, username: &str, query: UserReportQuery) -> Result<UserReport, ServiceError> {
    let (since, before) = (query.since, query.before);
    self
      .reports
      .user(username, window(since, before)?)
      .await
      .map_err(|e| failed("user", since, before, e))
  }
}

#[cfg(test)]
mod tests {
  use std::time::SystemTime;

  use reseek_transfer_records::fixtures::transfer_snapshot;
  use reseek_transfer_records::shown::ShownSpeeds;
  use soulseek_client::transfer::State;

  use super::*;

  #[tokio::test]
  async fn the_speed_of_a_transfer_under_way_is_the_speed_it_shows() {
    let telemetry = Telemetry::new(
      reseek_transfer_records::fixtures::transfers().await,
      CancellationToken::new(),
    );
    let shown = ShownSpeeds::default();
    let mut transfer = transfer_snapshot();
    transfer.state = State::InProgress;
    (transfer.size, transfer.start_offset) = (10_000, 0);
    transfer.bytes_transferred = 3000;
    transfer.start_time = Some(SystemTime::now() - Duration::from_secs(2));
    transfer.average_speed = 777.0;
    let speed = shown.progressed(&transfer);
    let family = telemetry.metrics().transfers();
    family.uploads.pace(std::slice::from_ref(&transfer), &shown);
    assert_eq!(family.uploads.figures().in_progress.total_speed, speed);
  }

  #[tokio::test]
  async fn the_metrics_hold_the_catalog_and_the_process() {
    let telemetry = Telemetry::new(
      reseek_transfer_records::fixtures::transfers().await,
      CancellationToken::new(),
    );
    telemetry.metrics().browse.requests_received.inc();
    let json = ReportService::metrics(&*telemetry).await.unwrap();
    assert_eq!(
      json["reseek_browse_requests_received"]
        .samples
        .as_ref()
        .unwrap()[0]
        .value,
      1.0
    );
    assert!(json.contains_key("tokio_workers"));
    let kpis = telemetry.kpis().await.unwrap();
    assert!(kpis.contains_key("reseek_dnet_children"));
    assert!(!kpis.contains_key("tokio_workers"));
    if cfg!(target_os = "linux") {
      assert!(
        json["process_resident_memory_bytes"]
          .samples
          .as_ref()
          .unwrap()[0]
          .value
          > 0.0
      );
    }
  }
}
