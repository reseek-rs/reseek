//! The log sinks, the log levels and the metrics endpoint.

use std::path::PathBuf;

use cascade::Cascade;
use serde::{Deserialize, Serialize};

use crate::enums::LogLevel;

/// Log outputs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Logger {
  /// Base URL of a Grafana Loki instance to push logs to.
  #[cascade(env = "RESEEK_LOKI", cli = "--loki")]
  pub loki: Option<String>,
  /// Disables log files.
  #[cascade(env = "RESEEK_NO_DISK_LOGGER", cli = "--no-disk-logger")]
  pub no_disk: bool,
  /// Disables color in the console log. Setting `NO_COLOR` to any non-empty value has the same
  /// effect.
  #[cascade(env = "RESEEK_NO_COLOR", cli = "--no-color")]
  pub no_color: bool,
  /// A file to write a trace of the daemon's own work to, which Perfetto and Chrome's tracing
  /// view open. While set, every answer also carries a `Server-Timing` header naming the stages
  /// of its request. For finding where time goes: the file grows for as long as the daemon runs.
  #[cascade(env = "RESEEK_PROFILE", cli = "--profile")]
  pub profile: Option<PathBuf>,
}

/// Log levels. Changes take effect immediately.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Logging {
  /// Minimum severity logged: `error`, `warn`, `info`, `debug` or `trace`. Debug mode lowers
  /// it to `debug`.
  #[cascade(env = "RESEEK_LOG_LEVEL", cli = "--log-level")]
  pub level: LogLevel,
  /// Log levels for individual crates or modules, such as `soulseek_client::distributed=trace`.
  #[cascade(env = "RESEEK_LOG_TARGETS", cli = "--log-target")]
  pub targets: Vec<String>,
}

impl Default for Logging {
  fn default() -> Self {
    Self {
      level: LogLevel::Info,
      targets: Vec::new(),
    }
  }
}

/// Prometheus metrics endpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Metrics {
  /// Serves Prometheus metrics.
  #[cascade(env = "RESEEK_METRICS", cli = "--metrics")]
  pub enabled: bool,
  /// Path of the metrics endpoint.
  #[cascade(env = "RESEEK_METRICS_URL", cli = "--metrics-url")]
  pub url: String,
  /// HTTP Basic credentials for the metrics endpoint.
  pub authentication: MetricsAuthentication,
}

impl Default for Metrics {
  fn default() -> Self {
    Self {
      enabled: false,
      url: "/metrics".to_string(),
      authentication: MetricsAuthentication::default(),
    }
  }
}

/// HTTP Basic credentials for the metrics endpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct MetricsAuthentication {
  /// Serves metrics without credentials.
  #[cascade(env = "RESEEK_METRICS_NO_AUTH", cli = "--metrics-no-auth")]
  pub disabled: bool,
  /// Metrics endpoint username.
  #[cascade(env = "RESEEK_METRICS_USERNAME", cli = "--metrics-username")]
  pub username: String,
  /// Metrics endpoint password.
  #[cascade(env = "RESEEK_METRICS_PASSWORD", cli = "--metrics-password", secret)]
  pub password: String,
}

impl Default for MetricsAuthentication {
  fn default() -> Self {
    Self {
      disabled: false,
      username: "reseek".to_string(),
      password: "reseek".to_string(),
    }
  }
}
