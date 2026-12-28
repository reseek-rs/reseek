//! An in-memory daemon for handler tests: a configuration in a temporary directory, the whole
//! request pipeline, and requests sent to it without a socket; a reader for its event stream;
//! a stand-in OpenID Connect provider; and a scripted Soulseek server.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

pub mod issuer;
pub mod ports;
pub mod routes;
pub mod soulseek;

use reseek_shares::testing::eventually;
use std::ffi::OsString;
use std::net::SocketAddr;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use cascade::{Overrides, Watcher};
use http_body_util::BodyExt;
use tokio_util::sync::CancellationToken;
use tower::ServiceExt;

use crate::app::AppState;
use crate::http::{Peer, Transport, pipeline};
use crate::logging::LogBuffer;
use crate::ui::Ui;
use reseek_auth::Auth;
use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::Defaults;

/// A daemon serving from a temporary directory.
pub struct TestApp {
  /// the application directory, which holds `config.toml`
  pub dir: tempfile::TempDir,
  /// the request pipeline
  pub router: Router,
  /// what the handlers share
  pub state: AppState,
}

/// What a request was answered with.
pub struct Answer {
  /// the status
  pub status: StatusCode,
  /// the headers
  pub headers: HeaderMap,
  /// the whole body
  pub body: Bytes,
}

impl Answer {
  /// The body as JSON.
  pub fn json(&self) -> serde_json::Value {
    serde_json::from_slice(&self.body)
      .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&self.body)))
  }
}

/// The environment of a test app that scans its shares at startup, as the daemon does unless told
/// otherwise.
pub const SCAN: (&str, &str) = ("RESEEK_NO_SHARE_SCAN", "false");

/// A daemon whose `config.toml` holds `config`, with the environment `env`.
pub async fn app(config: &str, env: &[(&str, &str)]) -> TestApp {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), config).unwrap();
  start(dir, env).await
}

/// A daemon serving from `dir`, which holds its `config.toml`, with the environment `env`.
async fn start(dir: tempfile::TempDir, env: &[(&str, &str)]) -> TestApp {
  let defaults = Defaults::new(Some(dir.path()));
  // tests never reach the release feed, and the startup share scan raises a job and its events
  // beside what the test does, so a test that wants one sets RESEEK_NO_SHARE_SCAN=false
  let mut quiet = vec![
    ("RESEEK_NO_VERSION_CHECK", "true"),
    ("RESEEK_NO_SHARE_SCAN", "true"),
  ];
  // nor do they reach a country database's host. a variable would outrank the file, whose
  // option a test changes while the daemon runs
  let config = std::fs::read_to_string(dir.path().join("config.toml")).unwrap();
  if !config.contains("country_database") {
    quiet.push(("RESEEK_USERS_COUNTRY_DATABASE", "off"));
  }
  let unset = quiet
    .iter()
    .filter(|(name, _)| env.iter().all(|(set, _)| set != name));
  let sources = Sources {
    env: env
      .iter()
      .chain(unset)
      .map(|(k, v)| (OsString::from(k), OsString::from(v)))
      .collect(),
    files: ConfigFiles::new(&[], dir.path()).unwrap(),
    cli: Vec::new(),
  };
  let overrides = Overrides::load(dir.path().join("overrides.toml")).unwrap();
  let watcher = Watcher::new(load::layers(&sources, &defaults, Some(overrides))).unwrap();
  let options = watcher.current().values.clone();
  let paths = defaults.resolve(&options).unwrap();
  paths.create().unwrap();
  let auth = Auth::open(&paths.databases(&options)).await.unwrap();
  let state = AppState::new(
    watcher,
    std::sync::Arc::new(LogBuffer::default()),
    auth,
    paths,
    CancellationToken::new(),
  )
  .await
  .unwrap();
  state.spawn_tasks();
  state.start().await;
  // the shares load or scan at startup changes the state; tests start once that is done
  state.shares.initialized().await;
  TestApp {
    dir,
    router: pipeline::app(state.clone(), Ui::Off),
    state,
  }
}

impl TestApp {
  /// The daemon stopped and started again on the same directory, with the environment `env`.
  pub async fn restarted(self, env: &[(&str, &str)]) -> TestApp {
    self.state.shutdown.cancel();
    self.state.stop().await;
    self.state.databases.close().await;
    start(self.dir, env).await
  }

  /// Writes `config` as the daemon's `config.toml` and loads it, which must change `key`, an
  /// option declared to take a restart; the change is then listed as waiting for one.
  pub async fn configure_for_restart(&self, config: &str, key: &str) {
    let schema = cascade::Schema::of::<reseek_config::Options>();
    assert_eq!(schema.field(key).unwrap().apply, cascade::Apply::Restart);
    std::fs::write(self.dir.path().join("config.toml"), config).unwrap();
    let change = self.state.config.reload().await.unwrap().unwrap();
    assert_eq!(change.by_apply.restart, [key]);
    assert_eq!(change.current.pending_restart, [key]);
  }

  /// Writes `config` as the daemon's `config.toml` and loads it, which must change `key`, an
  /// option that takes effect at once; nothing is then listed as waiting for a restart.
  pub async fn configure_live(&self, config: &str, key: &str) {
    std::fs::write(self.dir.path().join("config.toml"), config).unwrap();
    let change = self.state.config.reload().await.unwrap().unwrap();
    assert_eq!(change.by_apply.live, [key]);
    assert!(change.current.pending_restart.is_empty());
  }

  /// The same daemon serving a web UI whose page is `<html>app</html>`.
  pub fn with_page(mut self) -> Self {
    let web = self.dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "<html>app</html>").unwrap();
    self.router = pipeline::app(self.state.clone(), Ui::Directory(web));
    self
  }

  /// Sends `request` as if from `from` over plain HTTP.
  pub async fn send_from(&self, from: &str, mut request: Request<Body>) -> Answer {
    request.extensions_mut().insert(Peer {
      remote: Some(from.parse::<SocketAddr>().unwrap()),
      transport: Transport::Plain,
    });
    let response = self.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    Answer {
      status,
      headers,
      body,
    }
  }

  /// Sends `request` from the loopback address.
  pub async fn send(&self, request: Request<Body>) -> Answer {
    self.send_from("127.0.0.1:40000", request).await
  }

  /// Sends a `method` request for `uri` with the JSON `body` from the loopback address, and
  /// gives the status and the JSON answer, null when the answer is empty.
  pub async fn call(
    &self,
    method: &str,
    uri: &str,
    body: Option<serde_json::Value>,
  ) -> (u16, serde_json::Value) {
    let answer = self.send(request(method, uri, body)).await;
    let json = if answer.body.is_empty() {
      serde_json::Value::Null
    } else {
      answer.json()
    };
    (answer.status.as_u16(), json)
  }

  /// Sends `request` as if from `from` and reads the answer as an event stream.
  pub async fn stream_from(&self, from: &str, mut request: Request<Body>) -> Stream {
    request.extensions_mut().insert(Peer {
      remote: Some(from.parse::<SocketAddr>().unwrap()),
      transport: Transport::Plain,
    });
    let response = self.router.clone().oneshot(request).await.unwrap();
    Stream {
      status: response.status(),
      headers: response.headers().clone(),
      body: response.into_body(),
      text: String::new(),
    }
  }
}

/// An answer read as server-sent events.
pub struct Stream {
  /// the status
  pub status: StatusCode,
  /// the headers
  pub headers: HeaderMap,
  body: Body,
  text: String,
}

/// One server-sent event.
#[derive(Debug)]
pub struct Sse {
  /// its `id:` line
  pub id: Option<String>,
  /// its `event:` line
  pub event: String,
  /// its `data:` line, read as JSON
  pub data: serde_json::Value,
}

impl Sse {
  /// The sequence number in its id.
  pub fn seq(&self) -> u64 {
    let id = self.id.as_deref().expect("the event has an id");
    id.rsplit_once('-').unwrap().1.parse().unwrap()
  }
}

impl Stream {
  /// The next event, skipping comments and `retry`; `None` when the stream ended.
  pub async fn next(&mut self) -> Option<Sse> {
    loop {
      if let Some(end) = self.text.find("\n\n") {
        let block: String = self.text.drain(..end + 2).collect();
        let mut sse = Sse {
          id: None,
          event: String::new(),
          data: serde_json::Value::Null,
        };
        for line in block.lines() {
          if let Some(id) = line.strip_prefix("id: ") {
            sse.id = Some(id.to_string());
          } else if let Some(event) = line.strip_prefix("event: ") {
            sse.event = event.to_string();
          } else if let Some(data) = line.strip_prefix("data: ") {
            sse.data = serde_json::from_str(data).unwrap();
          }
        }
        if !sse.event.is_empty() {
          return Some(sse);
        }
        continue;
      }
      let frame = tokio::time::timeout(std::time::Duration::from_secs(10), self.body.frame())
        .await
        .expect("the stream sent nothing for 10 s")?
        .unwrap();
      if let Ok(data) = frame.into_data() {
        self.text.push_str(std::str::from_utf8(&data).unwrap());
      }
    }
  }

  /// Each event up to and including the first of type `stop`.
  pub async fn until(&mut self, stop: &str) -> Vec<Sse> {
    let mut seen = Vec::new();
    while let Some(sse) = self.next().await {
      let done = sse.event == stop;
      seen.push(sse);
      if done {
        return seen;
      }
    }
    panic!("the stream ended before {stop}: {seen:?}");
  }
}

/// `request` with the header `name` set to `value`.
pub fn with(mut request: Request<Body>, name: &'static str, value: &str) -> Request<Body> {
  request.headers_mut().append(name, value.parse().unwrap());
  request
}

/// The `name=value` part of the first `Set-Cookie` of `headers` naming `name`.
pub fn set_cookie(headers: &HeaderMap, name: &str) -> Option<String> {
  headers
    .get_all("set-cookie")
    .iter()
    .filter_map(|value| value.to_str().ok())
    .map(|value| value.split(';').next().unwrap_or_default().to_string())
    .find(|pair| pair.starts_with(&format!("{name}=")))
}

/// A configuration in which loopback is a trusted network, so requests sent with
/// [`TestApp::send`] come from an administrator.
pub const TRUSTED: &str = "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n";

/// How many jobs in the jobs list of `app` users started by sending files unasked.
pub async fn sent_jobs(app: &TestApp) -> usize {
  let (status, body) = app.call("GET", "/api/v0/jobs", None).await;
  assert_eq!(status, 200);
  let list: api_types::jobs::JobList = serde_json::from_value(body).unwrap();
  list
    .jobs
    .iter()
    .filter(|job| job.starter.kind == api_types::jobs::JobStarterKind::User)
    .count()
}

/// The index an agent uploads, with the shares it names.
pub struct AgentIndex {
  /// the directory that holds the index
  pub dir: tempfile::TempDir,
  /// the shares the index holds
  pub shares: Vec<api_types::shares::Share>,
  /// the index's database
  pub file: std::path::PathBuf,
}

/// The index of a daemon sharing the file `a.flac` in the share `alias`, as an agent uploads it.
pub async fn agent_index(alias: &str) -> AgentIndex {
  let dir = tempfile::tempdir().unwrap();
  let share = dir.path().join(alias);
  std::fs::create_dir_all(&share).unwrap();
  std::fs::write(share.join("a.flac"), "agent").unwrap();
  let config = format!("[shares]\ndirectories = [\"{}\"]\n", share.display());
  let holder = app(&config, &[SCAN]).await;
  let file = dir.path().join("dump.db");
  holder.state.shares.dump(&file).await.unwrap();
  AgentIndex {
    dir,
    shares: holder.state.shares.local_shares(),
    file,
  }
}

/// Loads into `shares` as the host of the agent `agent` the [`agent_index`] of `alias`, as the
/// agent's upload would.
pub async fn load_agent_host(
  shares: &std::sync::Arc<crate::shares::Shares>,
  agent: &str,
  alias: &str,
) {
  let index = agent_index(alias).await;
  shares
    .load_host(agent, index.shares, &index.file)
    .await
    .unwrap();
}

/// Every line logged on this thread, at any level, while the guard is held, as the daemon's log
/// buffer keeps it.
pub fn captured_logs() -> (std::sync::Arc<LogBuffer>, tracing::subscriber::DefaultGuard) {
  use tracing_subscriber::layer::SubscriberExt;
  let buffer = std::sync::Arc::new(LogBuffer::default());
  let subscriber = tracing_subscriber::registry().with(crate::logging::BufferLayer(buffer.clone()));
  (buffer, tracing::subscriber::set_default(subscriber))
}

/// An address outside every trusted network, for [`TestApp::send_from`].
pub const OUTSIDE: &str = "192.0.2.1:1";

/// A request to `uri` with `Host: localhost` and, when given, a JSON body.
pub fn request(method: &str, uri: &str, body: Option<serde_json::Value>) -> Request<Body> {
  let builder = Request::builder()
    .method(method)
    .uri(uri)
    .header("host", "localhost");
  match body {
    Some(body) => builder
      .header("content-type", "application/json")
      .body(Body::from(body.to_string()))
      .unwrap(),
    None => builder.body(Body::empty()).unwrap(),
  }
}

/// A request to `uri` with `Host: localhost` and the plain text `body`.
pub fn text_request(method: &str, uri: &str, body: &'static str) -> Request<Body> {
  Request::builder()
    .method(method)
    .uri(uri)
    .header("host", "localhost")
    .header("content-type", "text/plain")
    .body(Body::from(body))
    .unwrap()
}

/// What `bucket` grants in a fresh 100 ms: on a paused clock moved past the next refill, so the
/// limit in force then decides it, and `u32::MAX` for no limit.
pub async fn grants(bucket: &reseek_transfer_records::bucket::TokenBucket) -> u32 {
  let never = CancellationToken::new();
  granted(bucket.get(u32::MAX, &never))
    .await
    .expect("nothing cancels it")
}

/// What `asked`, a bucket's grant not yet polled, comes to in a fresh 100 ms, as [`grants`]
/// does.
pub async fn granted<T>(asked: impl Future<Output = T>) -> T {
  tokio::time::pause();
  tokio::time::advance(std::time::Duration::from_millis(100)).await;
  let granted = asked.await;
  tokio::time::resume();
  granted
}

/// Waits until the speed of a transfer of `app`'s is kept, which its first progress does.
pub async fn speed_kept(app: &TestApp) {
  let shown = app.state.network.shown_speeds();
  eventually("the transfer's progress keeps a speed", async || {
    shown.kept() > 0
  })
  .await;
}
