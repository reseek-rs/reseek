//! Logging: the console, the daily log files and the in-memory buffer, behind one filter that
//! `logging.level` and `logging.targets` change while running. `RUST_LOG`, when set, replaces
//! the filter the options give.

mod buffer;
mod file;
mod loki;
pub mod spans;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use reseek_shares::lock;
use tracing_appender::non_blocking::{NonBlockingBuilder, WorkerGuard};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::fmt::format::{DefaultFields, Writer};
use tracing_subscriber::fmt::{FormatFields, Layer as FmtLayer};
use tracing_subscriber::layer::{Layer, SubscriberExt};
use tracing_subscriber::{EnvFilter, Registry, reload};

pub use buffer::{BufferLayer, CAPACITY, LogBuffer};
pub use file::DailyFile;

use reseek_config::Options;
use reseek_config::enums::{DiagnosticLevel, LogLevel};
pub use reseek_shares::log_format::PROCESS_SPAN;
use reseek_shares::log_format::{Clock, Line};

/// How many lines may wait for the log file writer before new ones are dropped.
const FILE_QUEUE: usize = 128_000;

/// The installed logging: the filter that can be changed and the buffer the live log view
/// reads.
pub struct Logging {
  filter: reload::Handle<EnvFilter, Registry>,
  /// whether the filter asks for span times, which `spans::Times` reads
  timed: Arc<AtomicBool>,
  /// the restart-class inputs of the filter as the daemon started with them
  started: Started,
  buffer: Arc<LogBuffer>,
  /// whether `RUST_LOG` set the filter, which the options then do not change
  from_env: bool,
  /// flushes the log file when the process ends
  _file: Option<WorkerGuard>,
  /// flushes the trace file when the process ends. the guard is not `Sync`, hence the lock
  _profile: Mutex<Option<tracing_chrome::FlushGuard>>,
  /// the Loki sink until it is started, with the address it pushes to
  loki: Mutex<Option<(loki::Sink, String)>>,
}

/// The filter's inputs that only a restart changes: `debug` and `soulseek.diagnostic_level`.
#[derive(Clone, Copy)]
struct Started {
  /// debug mode, which lowers the level to at least `debug`
  debug: bool,
  /// the Soulseek client's level
  diagnostics: DiagnosticLevel,
}

/// Where the logs go besides the console.
pub struct Sinks {
  /// the log directory, `None` for no log files
  pub files: Option<PathBuf>,
  /// whether `NO_COLOR` is set to a non-empty value
  pub no_color_env: bool,
  /// the Grafana Loki instance to push to, `None` for none
  pub loki: Option<String>,
  /// the trace file to write, `None` for no profiling
  pub profile: Option<PathBuf>,
}

/// The field formatter of the console, a type of its own so a span's fields formatted with
/// color for the console are not reused by the log file.
struct ConsoleFields(DefaultFields);

impl<'writer> FormatFields<'writer> for ConsoleFields {
  fn format_fields<R: tracing_subscriber::field::RecordFields>(
    &self,
    writer: Writer<'writer>,
    fields: R,
  ) -> std::fmt::Result {
    self.0.format_fields(writer, fields)
  }
}

/// Installs the global subscriber for `options`.
pub fn init(options: &Options, sinks: Sinks) -> Result<Logging, String> {
  let from_env = std::env::var_os("RUST_LOG").is_some();
  let started = Started {
    debug: options.debug,
    diagnostics: options.soulseek.diagnostic_level,
  };
  let (filter, timed) = if from_env {
    let filter = EnvFilter::try_from_default_env().map_err(|e| format!("RUST_LOG: {e}"))?;
    // read as the filter was, so the two cannot disagree on whether it was set
    let timed = std::env::var("RUST_LOG").is_ok_and(|spelled| spans::timed(&spelled));
    (filter, timed)
  } else {
    let spelled = directives(options, started);
    (parsed(&spelled)?, spans::timed(&spelled))
  };
  let timed = Arc::new(AtomicBool::new(timed));
  let (filter, handle) = reload::Layer::new(filter);
  let color = !(options.logger.no_color || sinks.no_color_env);
  let console = FmtLayer::default()
    .fmt_fields(ConsoleFields(DefaultFields::new()))
    .event_format(Line {
      clock: Clock::Time,
      color,
    })
    .with_ansi(color)
    .with_writer(std::io::stdout);
  let (file, guard) = match sinks.files {
    Some(dir) => {
      let writer = DailyFile::new(dir, options.retention.logs);
      let (writer, guard) = NonBlockingBuilder::default()
        .lossy(true)
        .buffered_lines_limit(FILE_QUEUE)
        .finish(writer);
      let layer = FmtLayer::default()
        .event_format(Line {
          clock: Clock::DateTime,
          color: false,
        })
        .with_ansi(false)
        .with_writer(writer);
      (Some(layer), Some(guard))
    }
    None => (None, None),
  };
  let (loki_labels, loki_lines, loki) = match sinks.loki {
    Some(url) => {
      let labels = loki::Labels::default();
      let (queue, sink) = loki::channel(&url, labels.clone(), loki::CAPACITY);
      (Some(labels), Some(loki::lines(queue)), Some((sink, url)))
    }
    None => (None, None, None),
  };
  let buffer = Arc::new(LogBuffer::default());
  // the log filter is the sinks' own, so that profiling can open spans the logs leave out
  let logs = console
    .and_then(file)
    .and_then(BufferLayer(buffer.clone()))
    .and_then(loki_labels)
    .and_then(loki_lines)
    .and_then(spans::Times { on: timed.clone() })
    .with_filter(filter);
  let (profile, profile_guard) = match sinks.profile {
    Some(path) => {
      let (trace, guard) = tracing_chrome::ChromeLayerBuilder::new()
        .file(path)
        .trace_style(tracing_chrome::TraceStyle::Async)
        .include_args(true)
        .build();
      let layer = trace
        .and_then(spans::Stages)
        .with_filter(filter_fn(|metadata| {
          metadata.is_span() && metadata.target().starts_with("reseek")
        }));
      (Some(layer), Some(guard))
    }
    None => (None, None),
  };
  // set directly: `try_init` would also take over the `log` crate's records, now that the trace
  // file's crate turns that feature of tracing-subscriber on
  tracing::subscriber::set_global_default(tracing_subscriber::registry().with(logs).with(profile))
    .map_err(|e| e.to_string())?;
  Ok(Logging {
    filter: handle,
    timed,
    started,
    buffer,
    from_env,
    _file: guard,
    _profile: Mutex::new(profile_guard),
    loki: Mutex::new(loki),
  })
}

impl Logging {
  /// Applies `logging.level`, `logging.targets` and `soulseek.distributed_network.logging` from
  /// `options`; nothing when `RUST_LOG` set the filter.
  pub fn apply(&self, options: &Options) {
    if self.from_env {
      return;
    }
    let spelled = directives(options, self.started);
    match parsed(&spelled) {
      Ok(filter) => {
        if let Err(e) = self.filter.reload(filter) {
          tracing::error!(error = %e, "log filter not changed");
        } else {
          self.timed.store(spans::timed(&spelled), Ordering::Relaxed);
          tracing::debug!(level = options.logging.level.as_str(), targets = ?options.logging.targets, "log filter changed");
        }
      }
      Err(e) => tracing::warn!(error = %e, "log filter not changed"),
    }
  }

  /// Whether `RUST_LOG` set the filter.
  pub fn from_env(&self) -> bool {
    self.from_env
  }

  /// The last log records and the stream of new ones.
  pub fn buffer(&self) -> &Arc<LogBuffer> {
    &self.buffer
  }

  /// Starts pushing to Grafana Loki, when `logger.loki` names an instance; the lines logged
  /// before were queued for it.
  pub async fn start_loki(&self) -> Option<loki::Running> {
    let (sink, url) = lock(&self.loki).take()?;
    match reseek_core::outbound::client(None).await {
      Ok(client) => {
        tracing::info!(
          url = reseek_config::redact::url(&url),
          "forwarding logs to Grafana Loki"
        );
        Some(sink.start(client))
      }
      Err(e) => {
        tracing::error!(
          error = e,
          "logs not forwarded to Grafana Loki: no HTTP client"
        );
        None
      }
    }
  }
}

/// The filter `directives` spells.
fn parsed(directives: &str) -> Result<EnvFilter, String> {
  EnvFilter::builder()
    .parse(directives)
    .map_err(|e| e.to_string())
}

/// The target the Soulseek client logs under.
const CLIENT: &str = "soulseek_client";

/// The filter for `options`, spelled out: `logging.level`, at least `debug` in debug mode, then
/// the Soulseek client's level with its distributed network left out unless
/// `soulseek.distributed_network.logging` is on, then each of `logging.targets`, which can
/// override both. Debug mode and the client's level come from `started`.
fn directives(options: &Options, started: Started) -> String {
  let level = match (started.debug, options.logging.level) {
    (true, LogLevel::Error | LogLevel::Warn | LogLevel::Info) => LogLevel::Debug,
    (_, level) => level,
  };
  let client = match started.diagnostics {
    DiagnosticLevel::None => "off",
    DiagnosticLevel::Warning => "warn",
    DiagnosticLevel::Info => "info",
    DiagnosticLevel::Debug => "debug",
  };
  let mut directives = vec![level.as_str().to_string(), format!("{CLIENT}={client}")];
  if !options.soulseek.distributed_network.logging {
    directives.push(format!("{CLIENT}::distributed=off"));
  }
  directives.extend(options.logging.targets.iter().cloned());
  directives.join(",")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn the_filter_is_the_level_lowered_by_debug_then_the_client_then_the_targets() {
    let mut options = Options::default();
    let started = |debug, diagnostics| Started { debug, diagnostics };
    let quiet_tree = "soulseek_client=info,soulseek_client::distributed=off";
    assert_eq!(
      directives(&options, started(false, DiagnosticLevel::Info)),
      format!("info,{quiet_tree}")
    );
    // debug mode is read as the daemon started, whatever the current values say
    options.debug = true;
    assert_eq!(
      directives(&options, started(false, DiagnosticLevel::Info)),
      format!("info,{quiet_tree}")
    );
    options.debug = false;
    assert_eq!(
      directives(&options, started(true, DiagnosticLevel::Info)),
      format!("debug,{quiet_tree}")
    );
    options.logging.level = LogLevel::Trace;
    options.logging.targets = vec!["hyper=warn".into(), "reseek::http=trace".into()];
    options.soulseek.distributed_network.logging = true;
    assert_eq!(
      directives(&options, started(true, DiagnosticLevel::None)),
      "trace,soulseek_client=off,hyper=warn,reseek::http=trace"
    );
    assert!(
      parsed(&directives(
        &options,
        started(false, DiagnosticLevel::Debug)
      ))
      .is_ok()
    );
  }
}
