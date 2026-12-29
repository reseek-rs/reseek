//! Private conversations against the in-memory daemon: what a message received pushes, and a
//! message sent while the server is there.

use std::time::SystemTime;

use reseek::testing::soulseek::{self, Server};
use reseek::testing::{Sse, TRUSTED, app, request};
use reseek_messaging::testing;
use soulseek_client::Event;

#[tokio::test]
async fn only_a_new_server_notice_is_announced() {
  let app = app(TRUSTED, &[]).await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=application", None),
    )
    .await;
  stream.until("hello").await;
  let notice = |id, message: &str, replayed| soulseek_client::PrivateMessage {
    id,
    timestamp: SystemTime::now(),
    username: "server".into(),
    message: message.into(),
    replayed,
  };
  let messaging = &app.state.messaging;
  messaging
    .take(Event::PrivateMessage(notice(1, "old", true)))
    .await;
  messaging
    .take(Event::PrivateMessage(notice(2, "new", false)))
    .await;
  let frames = stream.until("application.serverMessage").await;
  let announced = frames.last().unwrap();
  assert_eq!(
    announced.data["message"], "new",
    "the replayed one is skipped"
  );
}

#[tokio::test]
async fn a_message_delivered_again_is_not_pushed_as_new() {
  let app = app(TRUSTED, &[]).await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=conversations", None),
    )
    .await;
  stream.until("hello").await;
  let message = |id, replayed| soulseek_client::PrivateMessage {
    id,
    timestamp: SystemTime::now(),
    username: "alice".into(),
    message: format!("hello {id}"),
    replayed,
  };
  // received live and left unread, delivered again at a reconnect, then a new one
  let messaging = &app.state.messaging;
  for (id, replayed) in [(1, false), (1, true), (2, false)] {
    messaging
      .take(Event::PrivateMessage(message(id, replayed)))
      .await;
  }
  let pushed = |frames: &[Sse]| frames.last().unwrap().data["message"].clone();
  let first = stream.until("conversations.message").await;
  let next = stream.until("conversations.message").await;
  assert_eq!(pushed(&first)["message"], "hello 1");
  assert!(
    first
      .iter()
      .any(|frame| frame.event == "conversations.update"),
    "the conversation, with its notification level, comes before its message"
  );
  assert_eq!(pushed(&next)["message"], "hello 2", "the repeat is no news");
  let redelivered: Vec<_> = next
    .iter()
    .filter(|frame| frame.event == "conversations.update")
    .map(|frame| frame.data["redelivered"].clone())
    .collect();
  assert_eq!(redelivered.len(), 2, "{redelivered:?}");
  assert_eq!(
    (
      &redelivered[0]["message"],
      &redelivered[0]["isAcknowledged"]
    ),
    (&serde_json::json!("hello 1"), &serde_json::json!(false)),
    "the update names the repeat"
  );
  assert_eq!(redelivered[1], serde_json::Value::Null);
}

#[tokio::test]
async fn a_message_the_server_took_is_stored_though_its_request_is_dropped() {
  use soulseek_client::soulseek_proto::ServerRequest;

  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::start(|_| Vec::new()).await;
  server.login(&app).await;
  // the writer is held until the request is gone
  let db = testing::database(&app.state.messaging).clone();
  let (holds, held) = tokio::sync::oneshot::channel();
  let (release, released) = std::sync::mpsc::channel::<()>();
  let holding = tokio::spawn(async move {
    db.write(move |_| {
      holds.send(()).unwrap();
      released.recv().unwrap();
      Ok(())
    })
    .await
  });
  held.await.unwrap();
  let to_alice = |request: &ServerRequest| {
    matches!(request, ServerRequest::PrivateMessage(m) if m.username == "alice").then_some(())
  };
  let body = Some(serde_json::json!({ "message": "hello" }));
  tokio::select! {
    (status, _) = app.call("POST", "/api/v0/conversations/alice/messages", body) => {
      panic!("answered {status} while the writer was held");
    }
    () = server.received(to_alice) => {}
  }
  release.send(()).unwrap();
  holding.await.unwrap().unwrap();
  let messaging = &app.state.services.messaging;
  reseek_shares::testing::eventually("the message sent was never stored", async || {
    messaging.conversation("alice", false).await.is_ok()
  })
  .await;
}

#[tokio::test]
async fn the_peer_of_a_conversation_watched_for_uploads_stays_watched_after_them() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::watching().await;
  server.login(&app).await;
  let (client, users) = (app.state.network.client(), &app.state.users);
  users.watch_for_uploads(client, "alice").await;
  // a message sent opens the conversation, whose peer is watched
  let body = Some(serde_json::json!({ "message": "hello" }));
  let (status, _) = app
    .call("POST", "/api/v0/conversations/alice/messages", body)
    .await;
  assert_eq!(status, 201);
  users.uploads_ended(client, "alice").await;
  assert!(users.is_watched("alice"));
  assert!(!server.unwatches("alice").await);
}
