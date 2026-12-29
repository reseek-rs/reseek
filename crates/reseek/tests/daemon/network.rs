use std::future::{Future, poll_fn};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Poll;
use std::time::Duration;

use api_types::logs::LogLevel;
use reseek::testing::{TRUSTED, app, captured_logs, ports, soulseek};
use serde_json::json;
use soulseek_client::session::State as ClientState;
use soulseek_client::soulseek_proto::server::PrivateRoomToggle;
use soulseek_client::soulseek_proto::{ServerRequest, ServerResponse};

/// The connect waits on its name lookup, which runs on the runtime's blocking pool: the test's
/// runtime has one blocking thread and the test holds it, so the lookup cannot end on its own
#[test]
fn a_disconnect_cancels_a_connect_that_has_begun_no_session_yet() {
  let runtime = tokio::runtime::Builder::new_current_thread()
    .enable_all()
    .max_blocking_threads(1)
    .build()
    .unwrap();
  runtime.block_on(async {
    let app = app(TRUSTED, &[]).await;
    let client = app.state.network.client();
    // a port nothing listens on, so a connect the disconnect missed fails on its own
    let port = ports::free_port();
    // the blocking thread, held until `release` drops, once it runs nothing else
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (running, holding) = tokio::sync::oneshot::channel();
    let holder = tokio::task::spawn_blocking(move || {
      running.send(()).unwrap();
      // nothing is sent: this ends when the sender drops, whether the test passes or panics
      held.recv().unwrap_err();
    });
    holding.await.unwrap();
    client
      .reconfigure(|config| config.server("localhost", port))
      .await
      .unwrap();
    let mut connecting = Box::pin(client.connect("me", "secret"));
    // one poll: the connect has its token and waits on the name lookup, no session begun
    let first = poll_fn(|cx| Poll::Ready(connecting.as_mut().poll(cx).is_pending())).await;
    assert!(first, "the connect ended in its first poll");
    assert_eq!(client.state(), ClientState::Disconnected);
    app.state.network.disconnect(None).await;
    // the lookup can end now, so a connect the disconnect missed goes on and fails by itself
    drop(release);
    let ended = connecting.await;
    assert!(
      matches!(&ended, Err(error) if error.is_canceled()),
      "{ended:?}"
    );
    assert_eq!(client.state(), ClientState::Disconnected);
    holder.await.unwrap();
  });
}

#[tokio::test]
async fn a_server_that_stays_down_is_one_info_line_per_attempt() {
  let (logs, _capturing) = captured_logs();
  // bound and not listening, so the port refuses connections and nothing else takes it
  let held = tokio::net::TcpSocket::new_v4().unwrap();
  held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
  let closed = held.local_addr().unwrap().port();
  let _app = soulseek::app(&format!(
    "[soulseek]\naddress = \"127.0.0.1\"\nport = {closed}\nusername = \"me\"\n\
     password = \"secret\"\n"
  ))
  .await;
  let failures = || {
    logs
      .snapshot()
      .iter()
      .filter(|record| record.message.starts_with("Failed to reconnect"))
      .count()
  };
  // the first attempt and two retries, after waits of up to a second and up to three
  tokio::time::timeout(Duration::from_secs(15), async {
    while failures() < 3 {
      tokio::time::sleep(Duration::from_millis(50)).await;
    }
  })
  .await
  .expect("three attempts failed in time");
  let records = logs.snapshot();
  let failed: Vec<usize> = records
    .iter()
    .enumerate()
    .filter(|(_, record)| record.message.starts_with("Failed to reconnect"))
    .map(|(i, _)| i)
    .collect();
  let first: Vec<&str> = records[..failed[0]]
    .iter()
    .filter(|record| record.level == LogLevel::Information)
    .map(|record| record.message.as_str())
    .filter(|line| line.starts_with("Attempting to connect") || line.starts_with("connecting"))
    .collect();
  assert_eq!(first.len(), 1, "{first:#?}");
  let retries = &records[failed[0]..failed[2]];
  let told: Vec<&str> = retries
    .iter()
    .filter(|record| record.level == LogLevel::Information)
    .map(|record| record.message.as_str())
    .collect();
  assert_eq!(told.len(), 2, "{told:#?}");
  assert!(
    told
      .iter()
      .all(|line| line.starts_with("Waiting before attempting to reconnect")),
    "{told:#?}"
  );
}

#[tokio::test]
async fn invitations_set_twice_while_a_tell_waits_reach_the_server_as_set_last() {
  let toggle = |accept| {
    ServerResponse::PrivateRoomToggle(PrivateRoomToggle {
      accept_invitations: accept,
    })
  };
  // the login's tell is left unanswered until the test answers it
  let answering = Arc::new(AtomicBool::new(false));
  let answers = answering.clone();
  let mut server = soulseek::Server::start(move |request| match request {
    ServerRequest::PrivateRoomToggle(asked) if answers.load(Ordering::SeqCst) => {
      vec![toggle(asked.accept_invitations)]
    }
    _ => Vec::new(),
  })
  .await;
  let app = soulseek::app(TRUSTED).await;
  server.login(&app).await;
  let told = |request: &ServerRequest| match request {
    ServerRequest::PrivateRoomToggle(asked) => Some(asked.accept_invitations),
    _ => None,
  };
  assert!(server.received(told).await, "taken unless turned off");

  for accept in [false, true] {
    let change = json!({ "set": { "chat.accept_private_room_invitations": accept } });
    let (status, body) = app.call("PATCH", "/api/v0/options", Some(change)).await;
    assert_eq!(status, 200, "{body}");
  }
  answering.store(true, Ordering::SeqCst);
  server.send(vec![toggle(true)]);
  let after = [server.received(told).await, server.received(told).await];
  assert_eq!(
    after,
    [true, true],
    "neither change tells the value before it"
  );
}
