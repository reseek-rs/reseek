//! What a block, or a group that blocks its members, does to the wall of a room we are in,
//! pushed on the event stream of the in-memory daemon.

use reseek::testing::{TRUSTED, TestApp, app, request};
use reseek_messaging::testing;
use reseek_shares::testing::eventually;
use soulseek_client::soulseek_proto::server::{RoomData, RoomTicker};
use soulseek_client::{Event, room};

/// A daemon with the configuration `config` in the room `indie`, where mallory's ticker is up.
async fn mallorys_ticker_up(config: &str) -> TestApp {
  let app = app(&format!("{TRUSTED}{config}"), &[]).await;
  let data = RoomData {
    name: "indie".into(),
    users: Vec::new(),
    private: None,
  };
  testing::enter(&app.state.messaging, &data, "me");
  let set = room::Event::TickerAdded {
    room: "indie".into(),
    ticker: RoomTicker {
      username: "mallory".into(),
      message: "listening".into(),
    },
  };
  app.state.messaging.take(Event::Room(set)).await;
  let messaging = &app.state.services.messaging;
  eventually("the ticker was never set", async || {
    messaging
      .tickers("indie")
      .await
      .is_ok_and(|tickers| !tickers.is_empty())
  })
  .await;
  app
}

#[tokio::test]
async fn a_block_and_its_end_reach_an_open_wall_at_once() {
  let app = mallorys_ticker_up("").await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("hello").await;
  // each change of the block pushes the room, its ticker marked as the block now says
  let mut wall_says = async |hidden: bool| loop {
    let frame = stream.until("rooms.update").await.pop().unwrap();
    if frame.data["tickers"][0]["hidden"] == hidden {
      return;
    }
  };
  let block = serde_json::json!({ "scopes": ["rooms"] });
  let path = "/api/v0/users/mallory/block";
  let answer = app.send(request("PUT", path, Some(block))).await;
  assert_eq!(answer.status, 200);
  wall_says(true).await;
  let answer = app.send(request("DELETE", path, None)).await;
  assert_eq!(answer.status, 204);
  wall_says(false).await;
}

#[tokio::test]
async fn a_block_that_hides_no_ticker_pushes_no_room() {
  let app = mallorys_ticker_up("").await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("hello").await;
  // eve has no ticker and mallory's block is only for uploads, so neither changes the wall;
  // the blocks are handled in order, so the first room pushed is the one mallory's hides
  let blocks = [
    ("eve", serde_json::json!({ "scopes": ["rooms"] })),
    ("mallory", serde_json::json!({ "scopes": ["uploads"] })),
    ("mallory", serde_json::json!({ "scopes": ["rooms"] })),
  ];
  for (username, block) in blocks {
    let path = format!("/api/v0/users/{username}/block");
    let answer = app.send(request("PUT", &path, Some(block))).await;
    assert_eq!(answer.status, 200);
  }
  let frame = stream.until("rooms.update").await.pop().unwrap();
  assert_eq!(frame.data["tickers"][0]["hidden"], true);
}

#[tokio::test]
async fn joining_and_leaving_a_group_that_blocks_from_rooms_reach_an_open_wall_at_once() {
  let app = mallorys_ticker_up("[transfers.groups.quiet]\nblocked_from = [\"rooms\"]\n").await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("hello").await;
  let mut wall_says = async |hidden: bool| loop {
    let frame = stream.until("rooms.update").await.pop().unwrap();
    if frame.data["tickers"][0]["hidden"] == hidden {
      return;
    }
  };
  let path = "/api/v0/users/mallory/groups";
  for (groups, hidden) in [(vec!["quiet"], true), (Vec::new(), false)] {
    let body = serde_json::json!({ "groups": groups });
    let answer = app.send(request("PUT", path, Some(body))).await;
    assert_eq!(answer.status, 204);
    wall_says(hidden).await;
  }
}
