//! The gap a login leaves in the history of the rooms we are in, pushed on the event stream of
//! the in-memory daemon.

use api_types::live::LiveFrame;
use chrono::{DateTime, Duration, SubsecRound, Utc};
use reseek::testing::{TRUSTED, app, request};
use reseek_messaging::testing;
use reseek_shares::db::timestamp;
use rusqlite::params;
use soulseek_client::soulseek_proto::server::RoomData;

#[tokio::test]
async fn a_login_pushes_its_gap_to_each_room_we_are_in_with_history_from_before_it() {
  let app = app(TRUSTED, &[]).await;
  let messaging = &app.state.messaging;
  let now = Utc::now();
  let ended = now - Duration::hours(1);
  testing::database(messaging)
    .write(move |conn| {
      conn.execute(
        "INSERT INTO sessions (logged_in_at, last_seen_at, ended_at) VALUES (?1, ?2, ?2)",
        params![timestamp(ended - Duration::hours(1)), timestamp(ended)],
      )?;
      conn.execute(
        "INSERT INTO sessions (logged_in_at, last_seen_at) VALUES (?1, ?1)",
        [timestamp(now)],
      )?;
      Ok(())
    })
    .await
    .unwrap();
  // "indie" has history from before the gap, "fresh" only from this login, "left" is one we
  // are no longer in
  let before = ended - Duration::minutes(5);
  for (room, at) in [("indie", before), ("fresh", now), ("left", before)] {
    testing::heard(messaging, room, "alice", "hi", at).await;
  }
  for room in ["indie", "fresh"] {
    let data = RoomData {
      name: room.into(),
      users: Vec::new(),
      private: None,
    };
    testing::enter(messaging, &data, "me");
  }
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("rooms.list").await;
  testing::push_gap(messaging).await;
  // a frame of the same topic after them, so every gap pushed is read before it
  app.state.live.publish(LiveFrame::RoomsList(Vec::new()));
  let gaps: Vec<serde_json::Value> = stream
    .until("rooms.list")
    .await
    .into_iter()
    .filter(|frame| frame.event == "rooms.gap")
    .map(|frame| frame.data)
    .collect();
  assert_eq!(gaps.len(), 1, "{gaps:?}");
  assert_eq!(gaps[0]["roomName"], "indie");
  let started: DateTime<Utc> = serde_json::from_value(gaps[0]["gap"]["startedAt"].clone()).unwrap();
  // the row keeps microseconds
  assert_eq!(started, ended.trunc_subsecs(6));
}
