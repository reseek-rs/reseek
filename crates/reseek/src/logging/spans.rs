//! How long spans take, read two ways. [`Times`] logs a span's busy and idle time as it closes,
//! for the spans the log filter lets through, while `reseek::logging::spans=trace` is in
//! `logging.targets`. [`Stages`] adds up the spans that close inside a request while the daemon
//! is profiled, which the HTTP host sends back as `Server-Timing`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tracing::span::{Attributes, Id};
use tracing::{Level, Span, Subscriber};
use tracing_subscriber::Registry;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

/// The name of the span a request runs in.
pub const REQUEST: &str = "request";

/// Whether `directives`, a log filter as `logging.targets` or `RUST_LOG` spell it, asks for the
/// lines [`Times`] logs. A filter that names span fields, which only `RUST_LOG` can, does not.
pub fn timed(directives: &str) -> bool {
  directives
    .parse::<Targets>()
    .is_ok_and(|targets| targets.would_enable(module_path!(), &Level::TRACE))
}

/// What [`Times`] keeps with a span.
struct Timing {
  opened: Instant,
  busy: Duration,
  /// when the span was last entered, while it is
  entered: Option<Instant>,
}

/// Logs each span's busy and idle time as it closes, while `on` is set.
pub struct Times {
  /// whether the log filter asks for the lines. a span opened while it does not is not timed
  pub on: Arc<AtomicBool>,
}

impl<S> Layer<S> for Times
where
  S: Subscriber + for<'a> LookupSpan<'a>,
{
  fn on_new_span(&self, _: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
    if !self.on.load(Ordering::Relaxed) {
      return;
    }
    if let Some(span) = ctx.span(id) {
      span.extensions_mut().insert(Timing {
        opened: Instant::now(),
        busy: Duration::ZERO,
        entered: None,
      });
    }
  }

  fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
    if !self.on.load(Ordering::Relaxed) {
      return;
    }
    if let Some(span) = ctx.span(id)
      && let Some(timing) = span.extensions_mut().get_mut::<Timing>()
    {
      timing.entered = Some(Instant::now());
    }
  }

  fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
    if let Some(span) = ctx.span(id)
      && let Some(timing) = span.extensions_mut().get_mut::<Timing>()
      && let Some(entered) = timing.entered.take()
    {
      timing.busy += entered.elapsed();
    }
  }

  fn on_close(&self, id: Id, ctx: Context<'_, S>) {
    let Some(span) = ctx.span(&id) else {
      return;
    };
    // taken out before the line is logged, as the sinks read the span's extensions to write it
    let Some(timing) = span.extensions_mut().remove::<Timing>() else {
      return;
    };
    let busy = timing.busy;
    let idle = timing.opened.elapsed().saturating_sub(busy);
    tracing::trace!(
      parent: &id,
      busy_ms = millis(busy),
      idle_ms = millis(idle),
      "span closed"
    );
  }
}

fn millis(duration: Duration) -> f64 {
  (duration.as_secs_f64() * 1_000_000.0).round() / 1000.0
}

/// When [`Stages`] saw a span open.
struct Opened(Instant);

/// The spans that closed inside a request so far, by name: how long they took together.
#[derive(Clone, Default)]
pub struct Closed(BTreeMap<&'static str, Duration>);

impl Closed {
  /// The value of a `Server-Timing` header: each stage by name with its milliseconds, then
  /// `total`, the time until the answer's headers were ready.
  pub fn server_timing(&self, total: Duration) -> String {
    self
      .0
      .iter()
      .map(|(name, took)| (*name, *took))
      .chain([("total", total)])
      .map(|(name, took)| format!("{name};dur={}", millis(took)))
      .collect::<Vec<_>>()
      .join(", ")
  }
}

/// Adds each span that closes inside a request to that request's [`Closed`]. Spans nest, so a
/// stage's time includes the stages inside it.
pub struct Stages;

impl<S> Layer<S> for Stages
where
  S: Subscriber + for<'a> LookupSpan<'a>,
{
  fn on_new_span(&self, _: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
    let Some(span) = ctx.span(id) else {
      return;
    };
    let mut extensions = span.extensions_mut();
    if span.name() == REQUEST {
      extensions.insert(Closed::default());
    } else {
      extensions.insert(Opened(Instant::now()));
    }
  }

  fn on_close(&self, id: Id, ctx: Context<'_, S>) {
    let Some(span) = ctx.span(&id) else {
      return;
    };
    let Some(Opened(opened)) = span.extensions_mut().remove::<Opened>() else {
      return;
    };
    let Some(request) = span.scope().skip(1).find(|s| s.name() == REQUEST) else {
      return;
    };
    if let Some(closed) = request.extensions_mut().get_mut::<Closed>() {
      *closed.0.entry(span.name()).or_default() += opened.elapsed();
    }
  }
}

/// The stages closed so far inside the request `span` runs, `None` unless the daemon is
/// profiled.
pub fn closed(span: &Span) -> Option<Closed> {
  span.with_subscriber(|(id, dispatch)| {
    let registry = dispatch.downcast_ref::<Registry>()?;
    registry.span(id)?.extensions().get::<Closed>().cloned()
  })?
}

#[cfg(test)]
mod tests {
  use std::sync::Mutex;

  use tracing::field::{Field, Visit};
  use tracing::{Event, info_span};
  use tracing_subscriber::EnvFilter;
  use tracing_subscriber::filter::filter_fn;
  use tracing_subscriber::layer::SubscriberExt;

  use super::*;

  /// Keeps each event as the span it was logged in and its fields.
  #[derive(Clone, Default)]
  struct Lines(Arc<Mutex<Vec<String>>>);

  struct Fields(String);

  impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
      self.0.push_str(&format!(" {}={value:?}", field.name()));
    }
  }

  impl<S> Layer<S> for Lines
  where
    S: Subscriber + for<'a> LookupSpan<'a>,
  {
    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
      let mut fields = Fields(String::new());
      event.record(&mut fields);
      let within = ctx.event_span(event).map_or("", |span| span.name());
      self
        .0
        .lock()
        .unwrap()
        .push(format!("{within}:{}", fields.0));
    }
  }

  fn logged(directives: &str, work: impl FnOnce()) -> Vec<String> {
    let lines = Lines::default();
    let on = Arc::new(AtomicBool::new(timed(directives)));
    let filter: EnvFilter = directives.parse().unwrap();
    let logs = lines.clone().and_then(Times { on }).with_filter(filter);
    tracing::subscriber::with_default(tracing_subscriber::registry().with(logs), work);
    lines.0.lock().unwrap().clone()
  }

  #[test]
  fn a_closing_span_logs_its_times_inside_itself_when_the_filter_asks() {
    let lines = logged("info,reseek::logging::spans=trace", || {
      let _work = info_span!("work").entered();
    });
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].starts_with("work: message=span closed busy_ms="));
    assert!(lines[0].contains(" idle_ms="));

    let quiet = logged("info", || {
      let _work = info_span!("work").entered();
    });
    assert_eq!(quiet, Vec::<String>::new());
  }

  #[test]
  fn a_request_names_the_spans_that_closed_inside_it_only_while_profiled() {
    let profile = Stages.with_filter(filter_fn(|metadata| metadata.is_span()));
    tracing::subscriber::with_default(tracing_subscriber::registry().with(profile), || {
      let request = info_span!(REQUEST);
      request.in_scope(|| {
        for _ in 0..2 {
          let _query = tracing::trace_span!("db_query").entered();
        }
        let _open = tracing::trace_span!("still_open").entered();
        let timing = closed(&request)
          .unwrap()
          .server_timing(Duration::from_millis(5));
        let stages: Vec<&str> = timing.split(", ").collect();
        assert_eq!(stages.len(), 2, "{timing}");
        assert!(stages[0].starts_with("db_query;dur="));
        assert_eq!(stages[1], "total;dur=5");
      });
    });
    tracing::subscriber::with_default(tracing_subscriber::registry(), || {
      assert!(closed(&info_span!(REQUEST)).is_none());
    });
  }
}
