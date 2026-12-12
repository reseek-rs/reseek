//! The relay controller inside the daemon: a start without relay mode deletes the indexes kept
//! for agents, and a peer asking for an agent's file is answered as the agent answers it, as
//! its upload's slot comes too.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use api_types::relay::{RelayMessage, RelayUploadOutcome};
use axum::body::{Body, Bytes};
use axum::http::Request;
use cascade::Lasts;
use reseek::testing::routes::KEY;
use reseek::testing::{TestApp, agent_index, app, load_agent_host, request, soulseek, with};
use reseek_peers::enqueue_download;
use reseek_relay::AgentCredential;
use reseek_relay::testing::{file_info, file_info_request, log_in, next, read, text};
use reseek_relay::{Controller, Form, Frame, Part, Piece, RelayStream, SocketError};
use reseek_relay_proto::credential::{Key, Purpose};
use reseek_shares::Shares;
use reseek_shares::testing::PATIENCE;
use reseek_uploads::NotQueued;
use soulseek_client::soulseek_proto;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::support::{edges, from};

const SECRET: &str = "nas-secret-0123456789";

/// The configuration of a controller with the agent `nas` configured.
fn controller_with_nas() -> String {
  format!(
    "[relay]\nenabled = true\nmode = \"controller\"\n\
     [relay.agents.nas]\ninstance_name = \"nas\"\nsecret = \"{SECRET}\"\n"
  )
}

/// The files under `dir` that hold the index of the agent `nas`.
fn kept_indexes(dir: &Path) -> Vec<PathBuf> {
  let mut found = Vec::new();
  for entry in std::fs::read_dir(dir).unwrap() {
    let path = entry.unwrap().path();
    if path.is_dir() {
      found.extend(kept_indexes(&path));
    } else if path
      .file_name()
      .is_some_and(|name| name.to_string_lossy().starts_with("shares.nas."))
    {
      found.push(path);
    }
  }
  found
}

#[tokio::test]
async fn a_start_without_relay_mode_deletes_the_kept_agent_indexes() {
  let controller = app(&controller_with_nas(), &[]).await;
  load_agent_host(&controller.state.shares, "nas", "Music").await;
  assert!(controller.state.shares.remove_host("nas"));
  assert!(!kept_indexes(controller.dir.path()).is_empty());

  let off = controller_with_nas().replace("enabled = true", "enabled = false");
  std::fs::write(controller.dir.path().join("config.toml"), off).unwrap();
  let plain = controller.restarted(&[]).await;
  assert!(plain.state.shares.away_hosts().is_empty());
  assert_eq!(kept_indexes(plain.dir.path()), Vec::<PathBuf>::new());
}

/// The configuration of a controller with the agent `nas` configured, which has `file_info` to
/// say whether it has a file, and loopback trusted for the API.
fn controller_config(file_info: &str) -> String {
  format!(
    "[relay]\nenabled = true\nmode = \"controller\"\n\
     [relay.controller_timeouts]\nfile_info = \"{file_info}\"\n\
     [relay.agents.nas]\ninstance_name = \"nas\"\nsecret = \"{SECRET}\"\n\
     [web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n"
  )
}

/// A controller of [`controller_config`], not connected.
async fn controller_asking_within(file_info: &str) -> (TestApp, Arc<Controller>) {
  let app = app(&controller_config(file_info), &[]).await;
  let controller = app.state.relay.controller.clone().unwrap();
  (app, controller)
}

/// The file `nas` shares, which its index holds.
const AGENT_FILE: &str = "Agent\\a.flac";

/// The token the controller hands `nas` on the socket `to_socket` and `from_socket` are the
/// agent's end of, to upload a share database of `database_bytes` with.
async fn share_token(
  to_socket: &mpsc::Sender<Result<Frame, SocketError>>,
  from_socket: &mut mpsc::Receiver<Frame>,
  database_bytes: u64,
) -> Uuid {
  let begin = RelayMessage::SharesBegin {
    schema_version: Shares::schema_version(),
    shares: Vec::new(),
    file_count: 1,
    directory_count: 1,
    database_bytes,
  };
  to_socket.send(text(begin)).await.unwrap();
  loop {
    if let RelayMessage::SharesToken { token, .. } = read(&next(from_socket).await) {
      return token;
    }
  }
}

/// The credential `nas` makes to upload its shares with `token`.
fn shares_credential(token: Uuid) -> String {
  Key::derive(SECRET, "nas").credential(Purpose::Shares, &token.to_string())
}

/// Uploads to `controller`, as `nas` on the socket it logged in on, which `to_socket` and
/// `from_socket` are the agent's end of, an index that holds [`AGENT_FILE`]; the agent is ready
/// once the upload is loaded.
async fn agent_ready(
  controller: &Controller,
  to_socket: &mpsc::Sender<Result<Frame, SocketError>>,
  from_socket: &mut mpsc::Receiver<Frame>,
) {
  let index = agent_index("Agent").await;
  let database = std::fs::read(&index.file).unwrap();
  let token = share_token(to_socket, from_socket, database.len() as u64).await;
  let caller = AgentCredential {
    agent: "nas".into(),
    credential: shares_credential(token),
    address: [127, 0, 0, 1].into(),
  };
  let part = |name: &str| {
    Piece::Part(Part {
      name: Some(name.to_string()),
      file_name: None,
    })
  };
  let pieces = [
    part("shares"),
    Piece::Bytes(serde_json::to_vec(&index.shares).unwrap().into()),
    Piece::End,
    part("database"),
    Piece::Bytes(database.into()),
    Piece::End,
  ];
  let form = Form::new(futures_util::stream::iter(pieces.map(Ok)));
  controller
    .receive_shares(token, caller, form)
    .await
    .unwrap();
}

/// What a peer asking `app` for [`AGENT_FILE`] is told.
async fn asked(app: &TestApp) -> Result<(), NotQueued> {
  enqueue_download(
    &edges(app),
    "alice",
    from("198.51.100.7"),
    &soulseek_proto::RemoteFilename::from(AGENT_FILE),
  )
  .await
}

/// An agent that is logged in but does not say in time whether it has a file gets the peer
/// told to ask again; one that says it does not have it gets the file refused as not shared.
#[tokio::test]
async fn a_file_its_agent_is_slow_to_find_has_the_peer_ask_again() {
  let (app, controller) = controller_asking_within("100ms").await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;

  let slow = asked(&app).await;
  assert!(matches!(slow, Err(NotQueued::Later)), "{slow:?}");

  let patient = BTreeMap::from([(
    "relay.controller_timeouts.file_info".to_string(),
    serde_json::json!("10s"),
  )]);
  app
    .state
    .config
    .set_overrides(patient, Vec::new(), "test", Lasts::UntilRestart, None)
    .await
    .unwrap();
  // the request the slow ask left unanswered
  file_info_request(&mut from_socket).await;
  let refused = {
    let asking = asked(&app);
    tokio::pin!(asking);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut asking => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, false, 0)).await.unwrap();
    asking.await
  };
  assert!(
    matches!(&refused, Err(NotQueued::Refused(reason)) if reason == "File not shared."),
    "{refused:?}"
  );
}

/// A scripted server where alice is online at a listener of the test's, logged in by `app`;
/// returns the listener, where the daemon's connections to her are read, and the server.
async fn alice_online(app: &TestApp) -> (tokio::net::TcpListener, soulseek::Server) {
  use soulseek_proto::server::{
    GetPeerAddressResponse, UserStats, UserStatus, WatchUserResponse, WatchedUser,
  };
  use soulseek_proto::{ServerRequest, ServerResponse, UserPresence};

  let alice = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = alice.local_addr().unwrap().port();
  let server = soulseek::Server::start(move |request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: port.into(),
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Online,
      is_privileged: false,
    })],
    ServerRequest::WatchUser(asked) => vec![ServerResponse::WatchUser(WatchUserResponse {
      username: asked.username.clone(),
      user: Some(WatchedUser {
        status: UserPresence::Online,
        stats: UserStats::default(),
        country_code: None,
      }),
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(app).await;
  (alice, server)
}

/// The first peer message the daemon sends on its next connection to the listener `alice`.
async fn first_told(alice: &tokio::net::TcpListener) -> soulseek_proto::PeerMessage {
  use reseek::testing::soulseek::next_frame;
  use soulseek_proto::frame::FrameKind;
  use soulseek_proto::{InitMessage, PeerMessage};

  let within = Duration::from_secs(10);
  let (mut stream, _) = tokio::time::timeout(within, alice.accept())
    .await
    .expect("the daemon connects to alice")
    .unwrap();
  let mut buffer = Vec::new();
  let init = next_frame(&mut stream, &mut buffer, FrameKind::Init).await;
  assert!(matches!(
    InitMessage::decode(&init).unwrap(),
    InitMessage::PeerInit(_)
  ));
  let told = tokio::time::timeout(
    within,
    next_frame(&mut stream, &mut buffer, FrameKind::Peer),
  )
  .await
  .expect("alice is told");
  PeerMessage::decode(&told).unwrap()
}

/// An upload accepted while its agent had the file, whose agent leaves before it answers again
/// as the upload's slot comes, is not failed as gone: the client offers alice the file, and the
/// agent is asked for its bytes when she asks for them.
#[tokio::test]
async fn an_upload_whose_agent_leaves_as_its_slot_comes_is_offered_to_its_peer() {
  use soulseek_proto::PeerMessage;
  use soulseek_proto::peer::TransferRequest;

  let app = soulseek::app(&controller_config("10s")).await;
  let controller = app.state.relay.controller.clone().unwrap();
  let (alice, _server) = alice_online(&app).await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;

  let queued = {
    let asking = asked(&app);
    tokio::pin!(asking);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut asking => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, true, 5)).await.unwrap();
    asking.await
  };
  assert!(queued.is_ok(), "{queued:?}");
  // the agent is asked again as the slot comes, and leaves before it answers
  file_info_request(&mut from_socket).await;
  assert!(controller.kick("nas"));

  let offered = first_told(&alice).await;
  assert!(
    matches!(
      &offered,
      PeerMessage::TransferRequest(TransferRequest::Upload { filename, .. })
        if filename.as_str() == AGENT_FILE
    ),
    "{offered:?}"
  );
}

/// An upload accepted while its agent had the file, whose agent says the file is gone when it is
/// asked again as the upload's slot comes, fails, and alice, who asked for it, is told it is not
/// shared, the answer her request would get now, so she stops waiting for it.
#[tokio::test]
async fn an_upload_whose_agent_lost_the_file_before_its_slot_is_denied_to_its_peer() {
  use soulseek_proto::PeerMessage;
  use soulseek_proto::peer::UploadDenied;

  let app = soulseek::app(&controller_config("10s")).await;
  let controller = app.state.relay.controller.clone().unwrap();
  let (alice, _server) = alice_online(&app).await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;

  let queued = {
    let asking = asked(&app);
    tokio::pin!(asking);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut asking => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, true, 5)).await.unwrap();
    asking.await
  };
  assert!(queued.is_ok(), "{queued:?}");
  // the agent is asked again as the slot comes, and no longer has the file
  let starting = file_info_request(&mut from_socket).await;
  to_socket.send(file_info(starting, false, 0)).await.unwrap();

  assert_eq!(
    first_told(&alice).await,
    PeerMessage::UploadDenied(UploadDenied {
      filename: AGENT_FILE.into(),
      reason: "File not shared.".into(),
    })
  );
  ended_as_gone(&app).await;
}

/// Waits for the upload to alice to end as one whose file is gone.
async fn ended_as_gone(app: &TestApp) {
  tokio::time::timeout(Duration::from_secs(10), async {
    loop {
      let (_, body) = app
        .call("GET", "/api/v0/transfers/uploads/alice", None)
        .await;
      let user: api_types::transfers::UserResponse = serde_json::from_value(body).unwrap();
      let ended = user.directories.into_iter().flat_map(|d| d.files).next();
      if ended.and_then(|t| t.exception).as_deref() == Some("File could not be found") {
        return;
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await
  .expect("the upload ends as gone");
}

/// A file we send alice unasked that the agent no longer has when the upload's slot comes fails,
/// and alice, who never asked for it, is told nothing: what she hears first from the daemon is
/// the browse it is asked for next.
#[tokio::test]
async fn a_file_sent_unasked_that_the_agent_lost_before_its_slot_ends_quietly() {
  use soulseek_proto::PeerMessage;

  let app = soulseek::app(&controller_config("10s")).await;
  let controller = app.state.relay.controller.clone().unwrap();
  let (alice, _server) = alice_online(&app).await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;

  let files = serde_json::json!({ "files": [AGENT_FILE] });
  let (status, answer) = {
    let sending = app.call("POST", "/api/v0/transfers/uploads/alice", Some(files));
    tokio::pin!(sending);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut sending => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, true, 5)).await.unwrap();
    sending.await
  };
  assert_eq!(
    (status, &answer["queued"]),
    (200, &serde_json::json!([AGENT_FILE]))
  );
  let starting = file_info_request(&mut from_socket).await;
  to_socket.send(file_info(starting, false, 0)).await.unwrap();
  ended_as_gone(&app).await;

  let browse = app.call("GET", "/api/v0/users/alice/browse", None);
  tokio::pin!(browse);
  let first = tokio::select! {
    first = first_told(&alice) => first,
    answer = &mut browse => panic!("the browse ended before alice heard anything: {answer:?}"),
  };
  assert_eq!(first, PeerMessage::BrowseRequest);
}

/// A file we send alice unasked that she then asks for herself, answered as queued already, is
/// hers to be told about: when the agent no longer has it as the upload's slot comes, she is
/// told it is not shared.
#[tokio::test]
async fn a_file_sent_unasked_then_asked_for_is_denied_once_the_agent_lost_it() {
  use soulseek_proto::PeerMessage;
  use soulseek_proto::peer::UploadDenied;

  let app = soulseek::app(&controller_config("10s")).await;
  let controller = app.state.relay.controller.clone().unwrap();
  let (alice, _server) = alice_online(&app).await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;

  let files = serde_json::json!({ "files": [AGENT_FILE] });
  let (status, answer) = {
    let sending = app.call("POST", "/api/v0/transfers/uploads/alice", Some(files));
    tokio::pin!(sending);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut sending => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, true, 5)).await.unwrap();
    sending.await
  };
  assert_eq!(
    (status, &answer["queued"]),
    (200, &serde_json::json!([AGENT_FILE]))
  );
  // the slot waits for the agent, and alice asks for the file meanwhile, which the agent has
  // when her request asks
  let starting = file_info_request(&mut from_socket).await;
  let answer = {
    let asking = asked(&app);
    tokio::pin!(asking);
    let id = tokio::select! {
      id = file_info_request(&mut from_socket) => id,
      answer = &mut asking => panic!("answered before the agent: {answer:?}"),
    };
    to_socket.send(file_info(id, true, 5)).await.unwrap();
    asking.await
  };
  assert!(answer.is_ok(), "alice's request is answered as queued");
  to_socket.send(file_info(starting, false, 0)).await.unwrap();
  assert_eq!(
    first_told(&alice).await,
    PeerMessage::UploadDenied(UploadDenied {
      filename: AGENT_FILE.into(),
      reason: "File not shared.".into(),
    })
  );
}

/// A daemon whose controller has `nas` configured, its routes open to the API key [`KEY`].
async fn keyed_controller() -> (TestApp, Arc<Controller>) {
  let config = format!(
    "{}[web.authentication.api_keys.robot]\nkey = \"{KEY}\"\nrole = \"administrator\"\n",
    controller_config("10s")
  );
  let app = app(&config, &[]).await;
  let controller = app.state.relay.controller.clone().unwrap();
  (app, controller)
}

/// The call `nas` makes to the upload route `route` with `token`, sending `body` as a form.
fn agent_upload(route: &str, token: Uuid, purpose: Purpose, body: Body) -> Request<Body> {
  let uri = format!("/api/v0/relay/controller/{route}/{token}");
  let mut sent = request("POST", &uri, None);
  *sent.body_mut() = body;
  let sent = with(sent, "content-type", "multipart/form-data; boundary=x");
  let sent = with(sent, "x-api-key", KEY);
  let sent = with(sent, "x-relay-agent", "nas");
  let credential = Key::derive(SECRET, "nas").credential(purpose, &token.to_string());
  with(sent, "x-relay-credential", &credential)
}

/// A body that never arrives, and whether anything asked it for its bytes.
fn untouched() -> (Body, Arc<AtomicBool>) {
  let asked = Arc::new(AtomicBool::new(false));
  let asking = asked.clone();
  let never = futures_util::stream::poll_fn(move |_| {
    asking.store(true, Ordering::Relaxed);
    Poll::<Option<Result<Bytes, std::io::Error>>>::Pending
  });
  (Body::from_stream(never), asked)
}

/// The token of the file request `controller` sends `nas` for `a.flac` as the upload `transfer`,
/// with the request waiting for the file on a task of its own.
async fn file_token(
  controller: &Arc<Controller>,
  from_socket: &mut mpsc::Receiver<Frame>,
  transfer: Uuid,
) -> (Uuid, JoinHandle<std::io::Result<RelayStream>>) {
  let opening = tokio::spawn({
    let controller = controller.clone();
    async move { controller.open_stream("nas", "a.flac", 0, transfer).await }
  });
  loop {
    if let RelayMessage::FileRequest { token, .. } = read(&next(from_socket).await) {
      return (token, opening);
    }
  }
}

/// A share upload sent over HTTP whose form lacks its database, or breaks off, is refused as a
/// bad request saying what is wrong with it.
#[tokio::test]
async fn a_share_upload_with_a_broken_form_is_refused() {
  let (app, controller) = keyed_controller().await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  let upload =
    |token, form: &'static str| agent_upload("shares", token, Purpose::Shares, form.into());

  let token = share_token(&to_socket, &mut from_socket, 1024).await;
  let shares_only = "--x\r\nContent-Disposition: form-data; name=\"shares\"\r\n\r\n[]\r\n--x--\r\n";
  let answer = app.send(upload(token, shares_only)).await;
  assert_eq!(answer.status, 400);
  assert_eq!(answer.json()["error"], "The database part is missing");

  let token = share_token(&to_socket, &mut from_socket, 1024).await;
  let broken_off = "--x\r\nContent-Disposition: form-data; name=\"shares\"\r\n\r\n[]";
  let answer = app.send(upload(token, broken_off)).await;
  assert_eq!(answer.status, 400);
  assert_eq!(
    answer.json()["error"],
    "field \"shares\" received with incomplete data"
  );
}

/// A share list that ends at its part's boundary is read as it is, whatever follows the
/// boundary: one that is not JSON is refused for that.
#[tokio::test]
async fn a_share_list_is_judged_where_its_part_ends() {
  let (app, controller) = keyed_controller().await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  let token = share_token(&to_socket, &mut from_socket, 1024).await;
  let cut = "--x\r\nContent-Disposition: form-data; name=\"shares\"\r\n\r\nnot json\r\n--x";
  let answer = app
    .send(agent_upload("shares", token, Purpose::Shares, cut.into()))
    .await;
  assert_eq!(answer.status, 400);
  assert_eq!(answer.json()["error"], "The share list is not valid JSON");
}

/// A file whose part ends at its boundary has arrived whole, whatever follows the boundary.
#[tokio::test]
async fn a_file_that_ends_at_its_boundary_arrives_whole() {
  let (app, controller) = keyed_controller().await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;
  let transfer = Uuid::new_v4();
  let (token, opening) = file_token(&controller, &mut from_socket, transfer).await;
  let cut = "--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.flac\"\r\n\r\n\
    abcde\r\n--x";
  let sending = app.send(agent_upload("files", token, Purpose::File, cut.into()));
  let reading = async {
    let mut stream = opening.await.unwrap().expect("the file arrives");
    let mut bytes = Vec::new();
    let read = stream.read_to_end(&mut bytes).await;
    controller.finished(transfer, RelayUploadOutcome::Succeeded, 5);
    (read.map(|_| bytes), ())
  };
  let (answer, (read, ())) =
    tokio::time::timeout(PATIENCE, async { tokio::join!(sending, reading) })
      .await
      .expect("the upload ends");
  assert_eq!(read.unwrap(), b"abcde");
  assert_eq!(answer.status, 200);
  assert_eq!(answer.json()["outcome"], "succeeded");
}

/// A share upload with a token handed out on a socket that is gone is refused before anything
/// of its body is read.
#[tokio::test]
async fn a_share_upload_on_a_gone_socket_is_refused_unread() {
  let (app, controller) = keyed_controller().await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  let token = share_token(&to_socket, &mut from_socket, 1024).await;
  assert!(controller.kick("nas"));
  let (body, asked) = untouched();
  let answer = tokio::time::timeout(
    Duration::from_secs(10),
    app.send(agent_upload("shares", token, Purpose::Shares, body)),
  )
  .await
  .expect("the call is answered without its body");
  assert_eq!(answer.status, 401);
  tokio::task::yield_now().await;
  assert!(!asked.load(Ordering::Relaxed));
}

/// A file upload with a token handed out on a socket that is gone is refused before anything of
/// its body is read.
#[tokio::test]
async fn a_file_upload_on_a_gone_socket_is_refused_unread() {
  let (app, controller) = keyed_controller().await;
  let (to_socket, mut from_socket, _served) =
    log_in(&controller, [127, 0, 0, 1].into(), SECRET).await;
  agent_ready(&controller, &to_socket, &mut from_socket).await;
  let (token, _opening) = file_token(&controller, &mut from_socket, Uuid::new_v4()).await;
  assert!(controller.kick("nas"));
  let (body, asked) = untouched();
  let answer = tokio::time::timeout(
    Duration::from_secs(10),
    app.send(agent_upload("files", token, Purpose::File, body)),
  )
  .await
  .expect("the call is answered without its body");
  assert_eq!(answer.status, 401);
  tokio::task::yield_now().await;
  assert!(!asked.load(Ordering::Relaxed));
}
