//! The pinned chats pushed on the event stream of the in-memory daemon.

use api_types::messaging::{ChatKind, ChatPin, ChatPins};
use reseek::testing::{TRUSTED, app, request};

fn room(name: &str) -> ChatPin {
  ChatPin {
    kind: ChatKind::Room,
    name: name.to_string(),
  }
}

fn user(name: &str) -> ChatPin {
  ChatPin {
    kind: ChatKind::User,
    name: name.to_string(),
  }
}

#[tokio::test]
async fn the_newest_revision_streamed_is_the_list_written_last() {
  let app = app(TRUSTED, &[]).await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("hello").await;
  let snapshot = stream.until("chat.pins").await;
  assert_eq!(snapshot.last().unwrap().data["revision"], 0);

  let messaging = &app.state.services.messaging;
  let (first, second) = tokio::join!(
    messaging.set_pins(vec![room("jazz")]),
    messaging.set_pins(vec![user("alice"), room("indie")]),
  );
  let mut heard = Vec::new();
  for _ in 0..2 {
    let frame = stream.until("chat.pins").await.pop().unwrap();
    heard.push(serde_json::from_value::<ChatPins>(frame.data).unwrap());
  }
  // the frames may come in either order, each with the revision its write committed with
  heard.sort_by_key(|pins| pins.revision);
  let mut answered = vec![first.unwrap(), second.unwrap()];
  answered.sort_by_key(|pins| pins.revision);
  assert_eq!(heard, answered);
  assert_eq!(
    heard.iter().map(|pins| pins.revision).collect::<Vec<_>>(),
    [1, 2]
  );
  assert_eq!(
    messaging.pins().await.unwrap(),
    heard[1],
    "the highest revision is what the database holds"
  );
}
