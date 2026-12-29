//! Searching the stored messages through the API of the in-memory daemon.

use chrono::Utc;
use reseek::testing::{TRUSTED, app, request};
use reseek_messaging::testing;

#[tokio::test]
async fn a_query_sqlite_cannot_read_is_the_callers_mistake() {
  let app = app(TRUSTED, &[]).await;
  let get = |q: &str| request("GET", &format!("/api/v0/messages?q={q}"), None);
  let bad = app.send(get("%22open")).await;
  assert_eq!(bad.status, 400, "{:?}", bad.body);
  assert_eq!(app.send(get("floyd")).await.status, 200);
}

#[tokio::test]
async fn room_name_narrows_the_search_and_the_stored_rooms_to_one_room() {
  let app = app(TRUSTED, &[]).await;
  for room in ["indie", "jazz"] {
    testing::heard(
      &app.state.messaging,
      room,
      "alice",
      "floyd tonight",
      Utc::now(),
    )
    .await;
  }
  let (status, hits) = app
    .call(
      "GET",
      "/api/v0/messages?q=floyd&kind=rooms&roomName=indie",
      None,
    )
    .await;
  assert_eq!(status, 200, "{hits}");
  let rooms: Vec<&str> = hits["items"]
    .as_array()
    .unwrap()
    .iter()
    .map(|hit| hit["roomName"].as_str().unwrap())
    .collect();
  assert_eq!(rooms, ["indie"], "{hits}");
  let (status, stored) = app
    .call("GET", "/api/v0/rooms/history?roomName=indie", None)
    .await;
  assert_eq!(status, 200, "{stored}");
  let rooms: Vec<&str> = stored["rooms"]
    .as_array()
    .unwrap()
    .iter()
    .map(|room| room["name"].as_str().unwrap())
    .collect();
  assert_eq!(rooms, ["indie"], "{stored}");
}
