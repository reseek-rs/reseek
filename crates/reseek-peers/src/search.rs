//! Answering other users' searches from what we share. A request waits for one of a fixed
//! number of workers, and is dropped when too many wait already. A worker checks the requester
//! against the blocks it remembers, the request against the configured filters, and that it
//! names something to look for; then it queries the shares, leaving out what the request and
//! the server exclude. Files found are offered to a requester who is online and not blocked at
//! their address, with our upload speed and the place they would take in our upload queue, or the
//! figures their groups are told.

use soulseek_client::soulseek_proto;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use api_types::users::blocking::BlockScope;
use regex::Regex;
use reseek_shares::LogLimiter;
use reseek_shares::patterns;
use soulseek_client::handler::{Matches as Reply, SearchReply};
use soulseek_client::{Client, Error as ClientError, ErrorKind, search};
use soulseek_proto::SearchQuery;
use soulseek_proto::peer::File;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, trace, warn};

use super::told::{Asked, Told};
use super::{Edges, blocked, log_refused};
use reseek_config::Options;
use reseek_network::options::QUERY_BUDGET;
use reseek_shares::View;
use reseek_telemetry::catalog::SearchMetrics;
use reseek_telemetry::millis;
use reseek_telemetry::registry::Gauge;

/// Requests dropped for too many waiting, which comes in bursts.
static CROWDED: LogLimiter = LogLimiter::new();
/// Requests dropped for a share query that took too long.
static SLOW: LogLimiter = LogLimiter::new();
/// Requests a request filter matched.
static FILTERED: LogLimiter = LogLimiter::new();
/// Our own statistics not fetched before a response.
static UNREFRESHED: LogLimiter = LogLimiter::new();

/// The workers that answer other users' searches, the requests waiting for one, and the
/// filters that turn requests away.
pub struct IncomingSearches {
  /// the workers, as many as the daemon started with
  slots: Semaphore,
  /// requests waiting for a worker
  waiting: AtomicUsize,
  /// the request filters as last compiled
  filters: RwLock<Arc<[Regex]>>,
  /// whether the filters match case, as the daemon started with
  case_sensitive: bool,
  /// ends the wait of every waiting request when the daemon stops
  shutdown: CancellationToken,
}

impl IncomingSearches {
  /// The workers and filters `options` give at startup; a waiting request gives up when
  /// `shutdown` is canceled.
  pub fn new(options: &Options, shutdown: CancellationToken) -> Self {
    let case_sensitive = options.flags.case_sensitive_regex;
    Self {
      slots: Semaphore::new(options.throttling.search.incoming.concurrency as usize),
      waiting: AtomicUsize::new(0),
      filters: RwLock::new(compile(&options.filters.search.request, case_sensitive)),
      case_sensitive,
      shutdown,
    }
  }

  /// How many requests wait for a worker now.
  pub fn waiting(&self) -> usize {
    self.waiting.load(Ordering::Acquire)
  }

  /// Compiles the request filters again from `patterns`, matching case as at startup.
  pub fn refilter(&self, patterns: &[String]) {
    let compiled = compile(patterns, self.case_sensitive);
    *self.filters.write().unwrap_or_else(PoisonError::into_inner) = compiled;
    info!(
      filters = patterns.len(),
      "Search request filters compiled again"
    );
  }

  /// Whether a request filter matches `text`.
  fn filtered(&self, text: &str) -> bool {
    // the filters are replaced whole, so even a poisoned lock holds a complete set
    let filters = self
      .filters
      .read()
      .unwrap_or_else(PoisonError::into_inner)
      .clone();
    filters.iter().any(|filter| filter.is_match(text))
  }

  /// A place among the waiting requests, shown in `depth`, unless `limit` or more wait already.
  fn wait<'a>(&'a self, limit: u32, depth: &'a Gauge) -> Option<Waiting<'a>> {
    let limit = limit as usize;
    let before = self
      .waiting
      .try_update(Ordering::AcqRel, Ordering::Acquire, |waiting| {
        (waiting < limit).then_some(waiting + 1)
      })
      .ok()?;
    depth.set((before + 1) as f64);
    Some(Waiting {
      searches: self,
      depth,
    })
  }
}

/// A request's place among those waiting for a worker. Dropping it leaves, whether the request
/// got a worker, was abandoned or the daemon stops, and shows how many still wait.
struct Waiting<'a> {
  searches: &'a IncomingSearches,
  depth: &'a Gauge,
}

impl Drop for Waiting<'_> {
  fn drop(&mut self) {
    let left = self.searches.waiting.fetch_sub(1, Ordering::AcqRel) - 1;
    self.depth.set(left as f64);
  }
}

/// The filters `patterns` make, matching case only when `case_sensitive`. Validation refuses a
/// pattern that does not compile, so one left out here is logged.
fn compile(patterns: &[String], case_sensitive: bool) -> Arc<[Regex]> {
  patterns
    .iter()
    .filter_map(|pattern| {
      patterns::compile(pattern, case_sensitive)
        .inspect_err(|e| warn!(filter = pattern, error = %e, "search request filter not used"))
        .ok()
    })
    .collect()
}

/// Counts a request dropped for want of capacity.
fn dropped(metrics: &SearchMetrics) {
  metrics.requests_dropped.inc();
  metrics.request_drop_rate.count_up(1);
}

/// The client left another user's search unanswered, as `dropped` says: counted and warned of
/// as a search the daemon drops itself is. One dropped for want of room never reached the
/// daemon, so it is counted as received too; one cut short for time was counted when it came.
pub fn dropped_by_client(edges: &Edges, dropped: &search::Dropped) {
  let metrics = &edges.telemetry.metrics().search;
  let (username, token) = (dropped.username.as_str(), dropped.token);
  match dropped.reason {
    search::DropReason::Busy => {
      metrics.requests_received.inc();
      metrics.request_receive_rate.count_up(1);
      self::dropped(metrics);
      if let Some(suppressed) = CROWDED.allow() {
        warn!(
          username,
          token, suppressed, "too many searches being answered; search request dropped"
        );
      }
    }
    search::DropReason::TimedOut => {
      self::dropped(metrics);
      if let Some(suppressed) = SLOW.allow() {
        warn!(
          username,
          token,
          query = dropped.query,
          suppressed,
          "search took too long to answer; search request dropped"
        );
      }
    }
    reason => {
      self::dropped(metrics);
      debug!(
        username,
        token,
        ?reason,
        "search request dropped by the client"
      );
    }
  }
}

/// Another user's search reached us: the files we offer them, or `None`.
pub async fn search(
  edges: &Edges,
  username: &str,
  token: u32,
  query: &SearchQuery,
) -> Option<SearchReply> {
  if edges.own_unasked(username, token) {
    debug!(token, "search from our own username dropped");
    return None;
  }
  let metrics = &edges.telemetry.metrics().search;
  metrics.requests_received.inc();
  metrics.request_receive_rate.count_up(1);
  let options = edges.config.current();
  let limit = options.values.throttling.search.incoming.circuit_breaker;
  let Some(waiting) = edges.searches.wait(limit, &metrics.request_queue_depth) else {
    dropped(metrics);
    if let Some(suppressed) = CROWDED.allow() {
      warn!(
        username,
        token, limit, suppressed, "too many searches waiting; search request dropped"
      );
    }
    return None;
  };
  let _worker = tokio::select! {
    worker = edges.searches.slots.acquire() => worker.expect("the workers are never closed"),
    () = edges.searches.shutdown.cancelled() => return None,
  };
  drop(waiting);
  let started = Instant::now();
  let reply = answer(edges, &options.values, username, token, query, started).await;
  let elapsed = millis(started);
  metrics.response_latency.observe(elapsed);
  metrics.response_latency_current.update(elapsed);
  let reply = reply?;
  metrics.responses_sent.inc();
  metrics.response_send_rate.count_up(1);
  Some(reply)
}

/// The files a search is answered with, and when they are more than everyone sees, the only
/// address the answer may go to.
pub(crate) struct Matches {
  pub(crate) files: Vec<File>,
  confined_to: Option<IpAddr>,
}

/// The answer to `username`'s search, worked out by a worker since `started`. An answer with
/// more than everyone sees goes only to the address the server reports for the searcher.
async fn answer(
  edges: &Edges,
  options: &Options,
  username: &str,
  token: u32,
  query: &SearchQuery,
  started: Instant,
) -> Option<SearchReply> {
  let Matches { files, confined_to } =
    matches(edges, options, username, token, query, started).await?;
  // the network goes only when the daemon stops
  let network = edges.network()?;
  let client = network.client();
  if client.username().is_none() {
    trace!(username, token, "logged out before answering a search");
    return None;
  }
  let users = &edges.users;
  // a group the statistics put them in may block them, so those are had before any check
  users.know_searcher(client, username).await;
  let reported = answerable(edges, username, client.users().address(username).await)?;
  if let Err(e) = network.refresh_user_statistics(false).await
    && let Some(suppressed) = UNREFRESHED.allow()
  {
    warn!(error = %e, suppressed, "own statistics not refreshed; the last ones are sent");
  }
  let to = confined_to
    .or_else(|| open_from(client, username))
    .unwrap_or(reported);
  let placement;
  let told = if users.is_blocked(username, Some(to), BlockScope::Uploads) {
    placement = users.placement_at(username, to);
    Told::blocked(edges, options, username, Asked::From(to), &placement)
  } else {
    placement = users.placement_searching(username, to).await;
    Told::placed(edges, options, username, Asked::From(to), &placement)
  };
  let figures = told.figures();
  let upload_speed = edges.state.current().user.statistics.upload_speed;
  trace!(
    username,
    token,
    files = files.len(),
    query = query.search_text(),
    "Sending search response"
  );
  let reply = SearchReply::Matches(
    Reply::new(files)
      .free_upload_slot(figures.free_slot)
      .upload_speed(told.upload_speed(upload_speed))
      .queue_length(figures.queue_length),
  );
  Some(match confined_to {
    Some(to) => SearchReply::Confined {
      reply: Box::new(reply),
      to,
    },
    None => reply,
  })
}

/// The files we would offer for `username`'s search, `None` when the requester is known to be
/// blocked, a request filter matches, the query names nothing to look for or nothing matches.
/// A group member's search sees more than everyone's only when its answer is bound for the
/// address the server reports for them: a connection open in their name must come from it.
pub(crate) async fn matches(
  edges: &Edges,
  options: &Options,
  username: &str,
  token: u32,
  query: &SearchQuery,
  started: Instant,
) -> Option<Matches> {
  let metrics = &edges.telemetry.metrics().search;
  if edges
    .users
    .remembers_blocked(username, BlockScope::Searches)
  {
    log_refused(username, BlockScope::Searches);
    return None;
  }
  let text = query.search_text();
  if edges.searches.filtered(&text) {
    if let Some(suppressed) = FILTERED.allow() {
      debug!(
        username,
        token,
        query = text,
        suppressed,
        "search request matches a request filter; not answered"
      );
    }
    return None;
  }
  if query.terms.is_empty() {
    trace!(
      username,
      token,
      query = text,
      "search names only exclusions"
    );
    return None;
  }
  let filtering = millis(started);
  metrics.filter_latency.observe(filtering);
  metrics.filter_latency_current.update(filtering);
  // the network goes only when the daemon stops
  let network = edges.network()?;
  let excluded = network.excluded_phrases();
  let limit = options.throttling.search.incoming.response_file_limit as usize;
  let open = open_from(network.client(), username);
  let (sees, confined_to) = edges.users.search_sees(username, open).await;
  let view = edges.shares.view(&sees);
  let query = excluding(query, &excluded);
  let files = query_shares(edges, &query, limit, &view, QUERY_BUDGET).await?;
  let querying = millis(started) - filtering;
  metrics.query_latency.observe(querying);
  metrics.query_latency_current.update(querying);
  if files.is_empty() {
    trace!(username, token, query = text, "no shared file matches");
    return None;
  }
  Some(Matches { files, confined_to })
}

/// Where the message connection open in `username`'s name comes from, which an answer goes out on;
/// `None` with none open.
fn open_from(client: &Client, username: &str) -> Option<IpAddr> {
  let remote = client.users().connection_address(username)?;
  Some(remote.ip())
}

/// `query` with the phrases the server excludes added to its exclusions, each once.
fn excluding(query: &SearchQuery, phrases: &[String]) -> SearchQuery {
  let mut exclusions = query.exclusions.clone();
  for phrase in phrases {
    if !exclusions.contains(phrase) {
      exclusions.push(phrase.clone());
    }
  }
  SearchQuery {
    terms: query.terms.clone(),
    exclusions,
  }
}

/// The files `query` matches that `view` sees, at most `limit` of them; `None` when the shares
/// take longer than `budget` to answer, which drops the request.
async fn query_shares(
  edges: &Edges,
  query: &SearchQuery,
  limit: usize,
  view: &View,
  budget: Duration,
) -> Option<Vec<File>> {
  match tokio::time::timeout(budget, edges.shares.search(query, Some(limit), view)).await {
    Ok(files) => Some(files),
    Err(_) => {
      dropped(&edges.telemetry.metrics().search);
      if let Some(suppressed) = SLOW.allow() {
        warn!(
          query = query.search_text(),
          budget_ms = budget.as_millis() as u64,
          suppressed,
          "share query took too long; search request dropped"
        );
      }
      None
    }
  }
}

/// The address the server gave for `username` in `lookup`, `None` when they are offline or
/// blocked from searches there.
fn answerable(
  edges: &Edges,
  username: &str,
  lookup: Result<SocketAddr, ClientError>,
) -> Option<IpAddr> {
  match lookup {
    Ok(endpoint) => {
      (!blocked(edges, username, Some(endpoint), BlockScope::Searches)).then(|| endpoint.ip())
    }
    Err(e) if e.kind() == ErrorKind::UserOffline => {
      trace!(username, "the requester went offline; no search response");
      None
    }
    Err(e) => {
      debug!(username, error = %e, "the requester's address was not found; no search response");
      None
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::harness::{self, Harness};

  /// Answers with the request filters `filters`, one worker and the fewest waiting requests the
  /// options allow.
  async fn answering(filters: &str) -> Harness {
    harness::edges(&format!(
      "[filters.search]\nrequest = [{filters}]\n\
       [throttling.search.incoming]\nconcurrency = 1\ncircuit_breaker = 100\n\
       [blocking]\nnetworks = [\"192.0.2.0/24\"]\n"
    ))
    .await
  }

  /// The value of the metric line that starts with `name `.
  fn metric(harness: &Harness, name: &str) -> f64 {
    let text = harness.exposed();
    let line = text
      .lines()
      .find(|line| line.starts_with(&format!("{name} ")))
      .unwrap_or_else(|| panic!("no {name} in {text}"));
    line.rsplit(' ').next().unwrap().parse().unwrap()
  }

  #[test]
  fn the_servers_phrases_join_the_exclusions_once() {
    let query = excluding(
      &SearchQuery::parse("abbey -live -Demo"),
      &["live".into(), "bootleg".into()],
    );
    assert_eq!(query.terms, ["abbey"]);
    assert_eq!(query.exclusions, ["live", "Demo", "bootleg"]);
  }

  #[tokio::test]
  async fn the_requester_must_be_online_and_not_blocked_at_their_address() {
    let harness = answering("").await;
    let edges = &harness.edges;
    let at =
      |ip: &str| -> Result<SocketAddr, ClientError> { Ok(format!("{ip}:2234").parse().unwrap()) };
    assert_eq!(
      answerable(edges, "alice", at("198.51.100.7")),
      Some("198.51.100.7".parse().unwrap())
    );
    assert_eq!(answerable(edges, "alice", at("192.0.2.9")), None);
    let offline = ClientError::new(ErrorKind::UserOffline, "user alice appears to be offline");
    assert_eq!(answerable(edges, "alice", Err(offline)), None);
  }

  #[tokio::test]
  async fn a_search_the_client_drops_counts_as_dropped_and_one_never_seen_as_received() {
    let harness = answering("").await;
    let dropped = |reason| search::Dropped {
      username: "alice".into(),
      token: 7,
      query: "abbey".into(),
      reason,
    };
    let (received, lost) = (
      || metric(&harness, "reseek_search_incoming_requests_received"),
      || metric(&harness, "reseek_search_incoming_requests_dropped"),
    );
    dropped_by_client(&harness.edges, &dropped(search::DropReason::Busy));
    assert_eq!((received(), lost()), (1.0, 1.0));
    // one cut short for time was counted as received when it reached the daemon
    dropped_by_client(&harness.edges, &dropped(search::DropReason::TimedOut));
    assert_eq!((received(), lost()), (1.0, 2.0));
  }

  #[tokio::test]
  async fn the_breaker_drops_at_the_limit_and_an_abandoned_wait_leaves() {
    let harness = answering("").await;
    let edges = &harness.edges;
    let worker = edges.searches.slots.acquire().await.unwrap();
    let query = SearchQuery::parse("abbey");
    let waiting: Vec<_> = (0..100)
      .map(|n| {
        let edges = edges.clone();
        let query = query.clone();
        tokio::spawn(async move { search(&edges, "alice", n, &query).await })
      })
      .collect();
    let deadline = Instant::now() + Duration::from_secs(10);
    while edges.searches.waiting() < 100 {
      assert!(Instant::now() < deadline, "the requests never queued");
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
      metric(&harness, "reseek_search_incoming_requests_dropped"),
      0.0,
      "the hundredth request waits"
    );
    let metrics = &edges.telemetry.metrics().search;
    assert_eq!(metrics.request_queue_depth.get(), 100.0);
    assert_eq!(search(edges, "alice", 100, &query).await, None);
    assert_eq!(metrics.requests_dropped.get(), 1.0);
    assert_eq!(metrics.request_drop_rate.current(), 1);
    assert_eq!(metrics.requests_received.get(), 101.0);

    for request in &waiting {
      request.abort();
    }
    for request in waiting {
      assert!(request.await.unwrap_err().is_cancelled());
    }
    assert_eq!(edges.searches.waiting(), 0);
    assert_eq!(metrics.request_queue_depth.get(), 0.0);
    drop(worker);
  }

  #[tokio::test]
  async fn a_share_query_that_takes_too_long_drops_the_request() {
    let harness = answering("").await;
    let edges = &harness.edges;
    // the index lives in memory and is read through its writer, held here until released
    let (holds, holding_now) = tokio::sync::oneshot::channel();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let index = edges.shares.database();
    let holding = tokio::spawn(async move {
      index
        .write(move |_| {
          holds.send(()).expect("the test waits for the hold");
          // a message or a dropped sender both end the hold
          let _ = held.recv();
          Ok(())
        })
        .await
    });
    holding_now.await.unwrap();
    let query = SearchQuery::parse("abbey");
    let files = query_shares(
      edges,
      &query,
      10,
      &View::everything(),
      Duration::from_millis(100),
    )
    .await;
    assert_eq!(files, None);
    assert_eq!(edges.telemetry.metrics().search.requests_dropped.get(), 1.0);
    release.send(()).unwrap();
    holding.await.unwrap().unwrap();
  }
}
