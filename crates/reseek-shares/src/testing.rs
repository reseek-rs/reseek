//! What the tests of this crate and of the crates using it share.

use std::sync::{Arc, Mutex};

/// A writer for a test's log lines, each clone writing into one buffer.
#[derive(Clone, Default)]
pub struct Lines(Arc<Mutex<Vec<u8>>>);

impl Lines {
  /// What was written so far.
  pub fn text(&self) -> String {
    String::from_utf8_lossy(&crate::lock(&self.0)).into_owned()
  }
}

impl std::io::Write for Lines {
  fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
    crate::lock(&self.0).extend_from_slice(bytes);
    Ok(bytes.len())
  }

  fn flush(&mut self) -> std::io::Result<()> {
    Ok(())
  }
}

/// The lines logged on this thread at a level and above while it is held, one per event as
/// [`logged`] writes them; for tests that log across awaits.
pub struct Logging {
  lines: Lines,
  _guard: tracing::subscriber::DefaultGuard,
}

impl Logging {
  /// Captures the lines at `level` and above.
  pub fn at(level: tracing::Level) -> Self {
    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
      .with_writer(move || writer.clone())
      .with_ansi(false)
      .with_max_level(level)
      .finish();
    Self {
      lines,
      _guard: tracing::subscriber::set_default(subscriber),
    }
  }

  /// The lines so far.
  pub fn text(&self) -> String {
    self.lines.text()
  }

  /// How many of the lines so far hold `message`.
  pub fn count(&self, message: &str) -> usize {
    self
      .text()
      .lines()
      .filter(|line| line.contains(message))
      .count()
  }
}

/// What `f` logged on this thread while it ran, one line per event as the text sink writes it,
/// without color; for tests whose behavior is a log line.
pub fn logged<T>(f: impl FnOnce() -> T) -> (T, String) {
  let logging = Logging::at(tracing::Level::TRACE);
  let result = f();
  (result, logging.text())
}

/// How long a test waits for what its own action brings about: far past what that takes on a
/// loaded machine, so a wait that runs out is a failure and not a slow run.
pub const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// Waits until `check` holds, asking again every 10 ms, and fails the test naming `what` once
/// [`PATIENCE`] has passed.
pub async fn eventually(what: &str, mut check: impl AsyncFnMut() -> bool) {
  let waited = tokio::time::timeout(PATIENCE, async {
    while !check().await {
      tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
  });
  assert!(waited.await.is_ok(), "waited {PATIENCE:?} in vain: {what}");
}
