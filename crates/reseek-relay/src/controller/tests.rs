//! An agent's socket served without a network, on a clock the test moves: an agent whose
//! shares are being scanned is waited for past the two minutes, but not past its deferral, an
//! agent whose configuration or API key no longer admits it is disconnected, a login checked
//! against a configuration that changed meanwhile is refused, a restarted agent replaces its
//! session while another device under its name is refused, a share upload cut off partway
//! leaves no file behind, a file in flight stops when its agent is kicked, and a socket the
//! agent stopped reading is given up.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use api_types::relay::{LoginFailure, RelayAgentState, RelayMessage};
use cascade::{Lasts, Overrides, Watcher};
use futures_util::StreamExt;
use reseek_shares::testing::{Logging, eventually};
use reseek_shares::{Shares, lock};
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{CloseFrame, Controller, Form, Frame, Part, Piece, Registration, SocketError};
use crate::AgentCredential;
use crate::testing::{
  DEVICE, Served, Stall, frame, is_ping, log_in, log_in_while, next, read, send_login, text,
};
use reseek_config::Options;
use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::Defaults;
use reseek_core::events::EventBus;
use reseek_core::live::Live;
use reseek_core::state::StateOwner;
use reseek_relay_proto::credential::{Key, Purpose};
use reseek_relay_proto::frames;
use reseek_telemetry::Telemetry;

const SECRET: &str = "nas-secret-0123456789";

/// What a controller is built from, which the tests change and read, with the directory it
/// serves from.
struct Harness {
  _dir: tempfile::TempDir,
  config: Watcher<Options>,
  state: StateOwner,
}

/// A controller of the configuration `config`, built without the daemon around it.
async fn harness(config: &str) -> (Harness, Arc<Controller>) {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), config).unwrap();
  let defaults = Defaults::new(Some(dir.path()));
  let sources = Sources {
    env: Vec::new(),
    files: ConfigFiles::new(&[], dir.path()).unwrap(),
    cli: Vec::new(),
  };
  let overrides = Overrides::load(dir.path().join("overrides.toml")).unwrap();
  let config = Watcher::new(load::layers(&sources, &defaults, Some(overrides))).unwrap();
  let paths = defaults.resolve(&config.current().values).unwrap();
  paths.create().unwrap();
  let shutdown = CancellationToken::new();
  let state = StateOwner::new(&config.current(), &paths, Live::new(shutdown.clone()));
  let setup = reseek_shares::Setup {
    cache: paths.cache.clone(),
    backups: paths.backups.clone(),
    downloads: paths.downloads.clone(),
    scan_at_startup: false,
    force_scan: false,
    volatile: false,
    case_sensitive: false,
    rescan_on_schedule: false,
    browse_caches: false,
    scans: Box::new(|_| Box::pin(async {})),
    publish: Box::new(|_| {}),
  };
  let shares = Shares::open(
    &config,
    |options: &Options| &options.shares,
    setup,
    shutdown.clone(),
  )
  .await
  .unwrap();
  let telemetry = Telemetry::new(
    reseek_transfer_records::fixtures::transfers().await,
    shutdown.clone(),
  );
  let controller = Controller::new(
    config.clone(),
    shares,
    EventBus::new(),
    state.clone(),
    telemetry,
    paths.downloads.clone(),
    shutdown,
  );
  let harness = Harness {
    _dir: dir,
    config,
    state,
  };
  (harness, controller)
}

/// Waits for the socket's next ping, which it sends only while it is open.
async fn pinged(from: &mut mpsc::Receiver<Frame>) {
  loop {
    let message = frame(from).await;
    assert!(!matches!(message, Frame::Close(_)), "{message:?}");
    if is_ping(&message) {
      return;
    }
  }
}

/// Sends the socket a ping and waits for its pong, by which it has handled what was sent before
/// and is still open.
async fn handled(to: &mpsc::Sender<Result<Frame, SocketError>>, from: &mut mpsc::Receiver<Frame>) {
  to.send(text(RelayMessage::Ping {})).await.unwrap();
  loop {
    let message = next(from).await;
    assert!(!matches!(message, Frame::Close(_)), "{message:?}");
    if read(&message) == (RelayMessage::Pong {}) {
      return;
    }
  }
}

/// The close frame the socket writes, waited for past any other frame.
async fn close_frame(from: &mut mpsc::Receiver<Frame>) -> Option<CloseFrame> {
  loop {
    if let Frame::Close(frame) = next(from).await {
      return frame;
    }
  }
}

/// The code of the close frame the socket writes, waited for.
async fn closed(from: &mut mpsc::Receiver<Frame>) -> Option<u16> {
  close_frame(from).await.map(|frame| frame.code)
}

#[tokio::test]
async fn a_scanning_agent_is_waited_for_until_its_deferral_runs_out() {
  let config = format!(
    "[relay]\nenabled = true\nmode = \"controller\"\n\
     [relay.controller_timeouts]\nsync_deferral = \"3m\"\n\
     [relay.agents.nas]\ninstance_name = \"nas\"\nsecret = \"{SECRET}\"\n"
  );
  let (_harness, controller) = harness(&config).await;
  tokio::time::pause();
  let (to_socket, mut from_socket, served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;

  // a ping every 15 seconds keeps the socket from going silent, a deferral every minute
  let deferral = RelayMessage::SyncDeferred {
    reason: "scanning".into(),
  };
  // the deferral ends 5 minutes after the login
  for quarter in 1..20u32 {
    tokio::time::advance(Duration::from_secs(15)).await;
    pinged(&mut from_socket).await;
    if quarter % 4 == 0 {
      to_socket.send(text(deferral.clone())).await.unwrap();
    }
    handled(&to_socket, &mut from_socket).await;
  }
  tokio::time::advance(Duration::from_secs(15)).await;
  let ended = close_frame(&mut from_socket).await.unwrap();
  assert_eq!(
    (ended.code, ended.reason.as_str()),
    (frames::close::TIMEOUT, "sync_timeout")
  );
  served.await.unwrap();
  assert!(controller.agents().is_empty());
}

#[tokio::test]
async fn an_agent_is_disconnected_once_its_networks_or_secret_no_longer_admit_it() {
  let (harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  // a user-keyed map is one value to the configuration, so each change sets the whole entry
  let set = |cidr: &str, secret: &str| {
    let agents = serde_json::json!({
      "nas": { "instance_name": "nas", "secret": secret, "cidr": cidr }
    });
    let set = BTreeMap::from([("relay.agents".to_string(), agents)]);
    harness
      .config
      .set_overrides(set, Vec::new(), "test", Lasts::UntilRestart, None)
  };

  let (_to_socket, mut from_socket, _served) = log_in(&controller, home, SECRET).await;
  set("10.0.0.0/8", SECRET).await.unwrap();
  assert_eq!(closed(&mut from_socket).await, Some(frames::close::KICKED));
  assert!(
    controller.agents().is_empty(),
    "narrowed out of its networks"
  );

  set("127.0.0.0/8", SECRET).await.unwrap();
  let (_to_socket, mut from_socket, _served) = log_in(&controller, home, SECRET).await;
  let rotated = "nas-secret-rotated-0123";
  set("127.0.0.0/8", rotated).await.unwrap();
  // a call made with the new secret before the change is followed is still refused, since the
  // socket logged in with the old one
  let token = Uuid::new_v4();
  let caller = AgentCredential {
    agent: "nas".into(),
    credential: Key::derive(rotated, "nas").credential(Purpose::Shares, &token.to_string()),
    address: home,
  };
  assert!(
    controller
      .authenticate(&caller, Purpose::Shares, token)
      .is_err()
  );
  assert_eq!(closed(&mut from_socket).await, Some(frames::close::KICKED));
  assert!(controller.agents().is_empty(), "its secret rotated");
}

/// A controller with the agent `nas` configured.
async fn controller() -> (Harness, Arc<Controller>) {
  let config = format!(
    "[relay]\nenabled = true\nmode = \"controller\"\n\
     [relay.agents.nas]\ninstance_name = \"nas\"\nsecret = \"{SECRET}\"\n"
  );
  harness(&config).await
}

/// A share upload token `controller` hands `nas` on the socket numbered `socket`.
fn share_token(controller: &Controller, socket: u64) -> Uuid {
  let begun = controller.begin_shares("nas", socket, Shares::schema_version(), 1024);
  match read(&Frame::Text(begun)) {
    RelayMessage::SharesToken { token, .. } => token,
    refused => panic!("no share token: {refused:?}"),
  }
}

/// A form whose part `name`, giving `file_name`, starts with `bytes`, and then nothing more comes.
fn stalled_form(name: &str, file_name: Option<&str>, bytes: &'static str) -> Form {
  let part = Part {
    name: Some(name.to_string()),
    file_name: file_name.map(str::to_string),
  };
  let start = [Piece::Part(part), Piece::Bytes(bytes.into())];
  Form::new(futures_util::stream::iter(start.map(Ok)).chain(futures_util::stream::pending()))
}

/// The share upload of `nas` from `home` with `token`, whose database part starts and then
/// nothing more comes, on a task of its own.
async fn stalled_share_upload(
  controller: &Arc<Controller>,
  home: IpAddr,
  token: Uuid,
) -> JoinHandle<Result<(), reseek_core::error::ServiceError>> {
  let caller = AgentCredential {
    agent: "nas".into(),
    credential: Key::derive(SECRET, "nas").credential(Purpose::Shares, &token.to_string()),
    address: home,
  };
  let form = stalled_form("database", None, "SQLite");
  tokio::spawn({
    let controller = controller.clone();
    async move { controller.receive_shares(token, caller, form).await }
  })
}

/// How many share uploads have a file in `controller`'s cache directory.
fn upload_files(controller: &Controller) -> usize {
  let cache = controller.shares.upload_file("nas");
  std::fs::read_dir(cache.parent().unwrap())
    .unwrap()
    .filter_map(Result::ok)
    .filter(|entry| entry.file_name().to_string_lossy().ends_with(".db.tmp"))
    .count()
}

#[tokio::test]
async fn a_share_upload_cut_off_partway_leaves_no_file_behind() {
  let (_harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  let _socket = log_in(&controller, home, SECRET).await;
  let socket = lock(&controller.registry).agents["nas"].socket;
  let token = share_token(&controller, socket);
  let upload = stalled_share_upload(&controller, home, token).await;
  eventually("the upload's file is written", async || {
    upload_files(&controller) > 0
  })
  .await;
  // the agent goes away: the call is dropped
  upload.abort();
  assert!(upload.await.unwrap_err().is_cancelled());
  eventually("the cut-off upload's file is removed", async || {
    upload_files(&controller) == 0
  })
  .await;
}

/// An agent whose index is too large asks again each time it dials: the refusal is warned
/// about once however its size changes, and again only after an upload was let in
#[tokio::test]
async fn a_share_upload_refused_again_is_warned_about_once() {
  let (_harness, controller) = controller().await;
  let schema = Shares::schema_version();
  let too_large = 1 << 40;
  let ((), logged) = reseek_shares::testing::logged(|| {
    // the index grows between dials
    for socket in 1..=3 {
      controller.begin_shares("nas", socket, schema, too_large + socket);
    }
    share_token(&controller, 4);
    controller.begin_shares("nas", 5, schema, too_large);
  });
  let warned = logged
    .lines()
    .filter(|line| line.contains("WARN") && line.contains("agent's share upload refused"))
    .count();
  assert_eq!(warned, 2, "{logged}");
}

#[tokio::test]
async fn a_share_upload_for_a_socket_no_longer_registered_is_refused_before_it_is_read() {
  let (_harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  let _socket = log_in(&controller, home, SECRET).await;
  // handed out on a socket that has closed since, the agent being registered on another
  let gone = lock(&controller.registry).agents["nas"].socket + 1;
  let token = share_token(&controller, gone);
  let upload = stalled_share_upload(&controller, home, token).await;
  let refused = tokio::time::timeout(Duration::from_secs(10), upload)
    .await
    .expect("the call is answered without reading the upload")
    .unwrap();
  assert_eq!(refused.unwrap_err().status(), 401);
  assert_eq!(upload_files(&controller), 0);
}

#[tokio::test]
async fn a_share_upload_stops_when_its_socket_leaves_so_the_next_one_may_send() {
  let (_harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  let _socket = log_in(&controller, home, SECRET).await;
  let socket = lock(&controller.registry).agents["nas"].socket;
  let token = share_token(&controller, socket);
  let upload = stalled_share_upload(&controller, home, token).await;
  eventually("the upload's file is written", async || {
    upload_files(&controller) > 0
  })
  .await;
  assert!(controller.kick("nas"));
  let stopped = tokio::time::timeout(Duration::from_secs(10), upload)
    .await
    .expect("the upload stops with its socket")
    .unwrap();
  assert_eq!(stopped.unwrap_err().status(), 409);
  let _socket = log_in(&controller, home, SECRET).await;
  let socket = lock(&controller.registry).agents["nas"].socket;
  share_token(&controller, socket);
  eventually("the stopped upload's file is removed", async || {
    upload_files(&controller) == 0
  })
  .await;
}

#[tokio::test]
async fn an_agent_whose_api_key_no_longer_lets_it_in_is_disconnected() {
  let (_harness, controller) = controller().await;
  tokio::time::pause();
  let admitted = Arc::new(AtomicBool::new(true));
  let (to_socket, mut from_socket, served) =
    log_in_while(&controller, [127, 0, 0, 1].into(), SECRET, admitted.clone()).await;
  tokio::time::advance(Duration::from_secs(15)).await;
  pinged(&mut from_socket).await;
  // a ping keeps the socket from going silent at the check
  handled(&to_socket, &mut from_socket).await;
  admitted.store(false, Ordering::Relaxed);
  // to the check at 30 seconds
  tokio::time::advance(Duration::from_secs(15)).await;
  assert_eq!(
    closed(&mut from_socket).await,
    Some(frames::close::UNAUTHORIZED)
  );
  served.await.unwrap();
  assert!(controller.agents().is_empty());
}

#[tokio::test]
async fn a_login_whose_agent_was_removed_while_it_was_checked_is_refused() {
  let (harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  // the login read the configuration and checked the credential with it; then the agent goes
  let removed = BTreeMap::from([("relay.agents".to_string(), serde_json::json!({}))]);
  harness
    .config
    .set_overrides(removed, Vec::new(), "test", Lasts::UntilRestart, None)
    .await
    .unwrap();
  let (outbound, _queued) = mpsc::channel(8);
  let registration = Registration {
    socket: controller.next_socket(),
    record: RelayAgentState {
      name: "nas".into(),
      ip_address: home.to_string(),
      connected_at: chrono::Utc::now(),
      ready: false,
      shares_updated_at: None,
      version: reseek_core::version::info().current,
      device: None,
    },
    outbound,
    address: home,
    secret: SECRET.into(),
    key: Key::derive(SECRET, "nas"),
    device: None,
    left: tokio_util::sync::CancellationToken::new(),
    close: Arc::default(),
  };
  assert_eq!(
    controller.register(registration),
    Err(LoginFailure::UnknownAgent)
  );
  assert!(controller.agents().is_empty());
}

/// A login on a share schema other than the controller's is refused for it; one that names no
/// schema, from an agent built before logins carried it, is let in for its share upload to be
/// checked.
#[tokio::test]
async fn a_login_on_another_share_schema_is_refused_for_it() {
  let (_harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  let admitted = Arc::new(AtomicBool::new(true));
  let other = Some(Shares::schema_version() + 1);
  let (_to_socket, mut from_socket, served) = send_login(
    &controller,
    home,
    SECRET,
    other,
    Some(DEVICE),
    admitted.clone(),
    Arc::default(),
  )
  .await;
  assert_eq!(
    read(&next(&mut from_socket).await),
    RelayMessage::LoginFailed {
      reason: LoginFailure::SchemaMismatch
    }
  );
  assert_eq!(
    closed(&mut from_socket).await,
    Some(frames::close::UNAUTHORIZED)
  );
  served.await.unwrap();
  assert!(controller.agents().is_empty());

  let (_to_socket, mut from_socket, _served) = send_login(
    &controller,
    home,
    SECRET,
    None,
    Some(DEVICE),
    admitted,
    Arc::default(),
  )
  .await;
  assert!(matches!(
    read(&next(&mut from_socket).await),
    RelayMessage::LoginOk { .. }
  ));
}

/// A login as `nas` from `device`, and how the controller answered it.
async fn log_in_from(controller: &Arc<Controller>, device: Option<Uuid>) -> (Served, RelayMessage) {
  let home: IpAddr = [127, 0, 0, 1].into();
  let admitted = Arc::new(AtomicBool::new(true));
  let schema = Some(Shares::schema_version());
  let (to_socket, mut from_socket, served) = send_login(
    controller,
    home,
    SECRET,
    schema,
    device,
    admitted,
    Arc::default(),
  )
  .await;
  let answer = read(&next(&mut from_socket).await);
  ((to_socket, from_socket, served), answer)
}

/// A socket of `controller`'s logged in as `nas` whose agent then stops reading it and sends a
/// ping, so the socket's task waits on writing the pong.
async fn stalled_socket(controller: &Arc<Controller>) -> Served {
  let stall = Arc::new(Stall::default());
  let (to_socket, mut from_socket, served) = send_login(
    controller,
    [127, 0, 0, 1].into(),
    SECRET,
    Some(Shares::schema_version()),
    Some(DEVICE),
    Arc::new(AtomicBool::new(true)),
    stall.clone(),
  )
  .await;
  assert!(matches!(
    read(&next(&mut from_socket).await),
    RelayMessage::LoginOk { .. }
  ));
  stall.on.store(true, Ordering::Relaxed);
  to_socket.send(text(RelayMessage::Ping {})).await.unwrap();
  eventually("the socket waits to write the pong", async || {
    stall.waited.load(Ordering::Relaxed)
  })
  .await;
  assert!(!served.is_finished());
  (to_socket, from_socket, served)
}

#[tokio::test]
async fn a_kicked_agent_that_stopped_reading_its_socket_is_let_go() {
  let (_harness, controller) = controller().await;
  tokio::time::pause();
  let (_to_socket, _from_socket, served) = stalled_socket(&controller).await;
  assert!(controller.kick("nas"));
  tokio::time::timeout(Duration::from_secs(1), served)
    .await
    .expect("the socket's task ends")
    .unwrap();
  assert!(controller.agents().is_empty());
}

#[tokio::test]
async fn a_socket_that_takes_no_frame_for_its_silence_is_given_up() {
  let (_harness, controller) = controller().await;
  tokio::time::pause();
  let (_to_socket, _from_socket, served) = stalled_socket(&controller).await;
  tokio::time::timeout(frames::SILENCE + Duration::from_secs(1), served)
    .await
    .expect("the socket's task ends")
    .unwrap();
  assert!(controller.agents().is_empty());
}

/// The relay's warnings among the lines `logging` captured past the first `seen` of them, which
/// moves past them.
fn warnings(logging: &Logging, seen: &mut usize) -> Vec<String> {
  let warned: Vec<String> = logging
    .text()
    .lines()
    .filter(|line| line.contains("WARN") && line.contains("relay"))
    .map(str::to_string)
    .collect();
  let since = warned[*seen..].to_vec();
  *seen = warned.len();
  since
}

/// An agent that logs in again from its device, as after a restart its controller has not
/// noticed yet, replaces its earlier session without a warning; another device logging in under
/// its name is refused for it, warned about once while it keeps trying, across a restart of the
/// first, and listed in the state until it stops or the first one leaves, and then gets in.
#[tokio::test]
async fn a_restarted_agent_replaces_its_session_and_another_device_is_refused() {
  let (harness, controller) = controller().await;
  let logging = Logging::at(tracing::Level::WARN);
  let mut seen = 0;
  let ((_first, mut first, _), answer) = log_in_from(&controller, Some(DEVICE)).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));

  let ((to_restarted, mut restarted, _), answer) = log_in_from(&controller, Some(DEVICE)).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));
  assert_eq!(closed(&mut first).await, Some(frames::close::SUPERSEDED));
  assert_eq!(warnings(&logging, &mut seen), Vec::<String>::new());
  let agents = controller.agents();
  assert_eq!(agents.len(), 1);
  assert_eq!(agents[0].device.as_deref(), Some("1a2b3c4d"));

  let other = Uuid::from_u128(0x5e6f7a8b_0000_4000_8000_000000000002);
  for attempt in 0..2 {
    let ((_, mut refused, served), answer) = log_in_from(&controller, Some(other)).await;
    assert_eq!(
      answer,
      RelayMessage::LoginFailed {
        reason: LoginFailure::AnotherDevice
      },
      "attempt {attempt}"
    );
    assert_eq!(
      closed(&mut refused).await,
      Some(frames::close::UNAUTHORIZED)
    );
    served.await.unwrap();
  }
  let warned = warnings(&logging, &mut seen);
  assert_eq!(warned.len(), 1, "{warned:?}");
  assert!(
    warned[0].contains("another device is connected as this agent")
      && warned[0].contains(&other.to_string()),
    "{warned:?}"
  );
  // the connected agent stays
  handled(&to_restarted, &mut restarted).await;
  let state = harness.state.current();
  let refused = &state.relay.refused_devices;
  assert_eq!(refused.len(), 1);
  assert_eq!(refused[0].entry, "nas");
  assert_eq!(refused[0].device, "5e6f7a8b");

  // the connected agent restarts: the other device is still refused, listed and not warned
  // about again
  let ((to_restarted, mut restarted, _), answer) = log_in_from(&controller, Some(DEVICE)).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));
  assert_eq!(harness.state.current().relay.refused_devices.len(), 1);
  let (_, answer) = log_in_from(&controller, Some(other)).await;
  assert_eq!(
    answer,
    RelayMessage::LoginFailed {
      reason: LoginFailure::AnotherDevice
    }
  );
  assert_eq!(warnings(&logging, &mut seen), Vec::<String>::new());
  handled(&to_restarted, &mut restarted).await;

  // a device that stopped dialing is forgotten, and warned about again once it is back
  for refused in lock(&controller.registry).refused_devices.values_mut() {
    refused.at -= super::REFUSED_LISTED;
  }
  controller.forget_refused_devices();
  assert!(harness.state.current().relay.refused_devices.is_empty());
  let (_, answer) = log_in_from(&controller, Some(other)).await;
  assert_eq!(
    answer,
    RelayMessage::LoginFailed {
      reason: LoginFailure::AnotherDevice
    }
  );
  assert_eq!(warnings(&logging, &mut seen).len(), 1);
  assert_eq!(harness.state.current().relay.refused_devices.len(), 1);

  assert!(controller.kick("nas"));
  assert!(harness.state.current().relay.refused_devices.is_empty());
  let (_, answer) = log_in_from(&controller, Some(other)).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));
  assert_eq!(controller.agents()[0].device.as_deref(), Some("5e6f7a8b"));
}

/// A login that gives no device id, from an agent built before logins carried one, replaces
/// the session under its name as any login did then, and one with an id replaces it in turn.
#[tokio::test]
async fn a_login_without_a_device_id_replaces_the_session_under_its_name() {
  let (_harness, controller) = controller().await;
  let ((_first, mut first, _), _) = log_in_from(&controller, Some(DEVICE)).await;
  let ((_older, mut older, _), answer) = log_in_from(&controller, None).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));
  assert_eq!(closed(&mut first).await, Some(frames::close::SUPERSEDED));
  let (_, answer) = log_in_from(&controller, Some(DEVICE)).await;
  assert!(matches!(answer, RelayMessage::LoginOk { .. }));
  assert_eq!(closed(&mut older).await, Some(frames::close::SUPERSEDED));
}

#[tokio::test]
async fn a_kicked_agents_file_in_flight_stops_and_the_upload_reading_it_fails() {
  let (_harness, controller) = controller().await;
  let home: IpAddr = [127, 0, 0, 1].into();
  let (_to_socket, mut from_socket, _served) = log_in(&controller, home, SECRET).await;
  lock(&controller.registry)
    .agents
    .get_mut("nas")
    .unwrap()
    .record
    .ready = true;
  let opening = tokio::spawn({
    let controller = controller.clone();
    async move {
      controller
        .open_stream("nas", "a.flac", 0, Uuid::new_v4())
        .await
    }
  });
  let token = loop {
    if let RelayMessage::FileRequest { token, .. } = read(&next(&mut from_socket).await) {
      break token;
    }
  };
  // the file's first bytes arrive, then nothing more for now
  let form = stalled_form("file", Some("a.flac"), "first bytes");
  let caller = AgentCredential {
    agent: "nas".into(),
    credential: Key::derive(SECRET, "nas").credential(Purpose::File, &token.to_string()),
    address: home,
  };
  let sending = tokio::spawn({
    let controller = controller.clone();
    async move { controller.receive_file(token, caller, form).await }
  });
  let mut stream = opening.await.unwrap().expect("the file arrives");
  let mut first = [0u8; 5];
  stream.read_exact(&mut first).await.unwrap();
  assert_eq!(&first, b"first");

  assert!(controller.kick("nas"));
  let sent = tokio::time::timeout(Duration::from_secs(10), sending)
    .await
    .expect("the agent's call ends")
    .unwrap();
  assert_eq!(sent.unwrap_err().status(), 409);
  let mut rest = Vec::new();
  let read = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut rest))
    .await
    .expect("the upload's read ends");
  assert_eq!(
    read.unwrap_err().kind(),
    std::io::ErrorKind::ConnectionAborted
  );
}
