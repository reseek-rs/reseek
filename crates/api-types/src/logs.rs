//! Log records as the live log view shows them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How severe a log record is, named as `logging.level` names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum LogLevel {
  /// per-item detail
  Trace,
  /// the narrative that explains why something happened
  Debug,
  /// a lifecycle event
  Info,
  /// degraded or misconfigured, still running
  Warn,
  /// something an operator must act on
  Error,
}

/// One log line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
  /// when it was logged
  pub logged_at: DateTime<Utc>,
  /// the module that logged it, such as `reseek::http`
  #[schema(example = "reseek::http")]
  pub context: String,
  /// what the module logged it for, such as a share host or a relay agent, when it says
  pub sub_context: Option<String>,
  /// how severe it is
  pub level: LogLevel,
  /// the message followed by its fields, each as ` name=value`
  pub message: String,
}
