//! A user's activity through the API: the kinds merged newest first, and read on page by page.

use api_types::events::{Event, UnblockReason, UserBlocked, UserUnblocked};
use api_types::transfers::{TransferDirection, TransferOutcome, TransferStates};
use api_types::users::blocking::BlockScope;
use chrono::{DateTime, Utc};
use reseek::testing::{TRUSTED, app};
use reseek_messaging::testing::{PrivateLine, database, write_conversation};
use reseek_shares::testing::eventually;
use reseek_transfer_records::fixtures::{Row, insert};
use serde_json::{Value, json};

/// What an entry is, without its ids.
fn told(entry: &Value) -> Value {
  let mut entry = entry.clone();
  entry.as_object_mut().unwrap().remove("id");
  entry
}

#[tokio::test]
async fn a_users_activity_is_merged_newest_first_and_read_on_from_a_page() {
  let app = app(TRUSTED, &[]).await;
  // the day before yesterday, which the cleanup at the daemon's start keeps the events of
  let day = (Utc::now() - chrono::Duration::days(2)).date_naive();
  let at = |time: &str| -> DateTime<Utc> { format!("{day}T{time}Z").parse().unwrap() };
  let mut ended = Row::new(
    "alice",
    TransferDirection::Download,
    TransferStates::Completed(TransferOutcome::Errored),
  );
  ended.filename = "@@a\\one.flac".to_string();
  ended.requested_at = at("07:00:00");
  ended.ended_at = Some(at("12:00:00"));
  ended.exception = Some("Connection reset".to_string());
  ended.removed = true;
  let mut waiting = Row::new(
    "alice",
    TransferDirection::Upload,
    TransferStates::QueuedLocally,
  );
  waiting.filename = "@@b\\two.flac".to_string();
  waiting.requested_at = at("09:00:00");
  let other = Row::new("bob", TransferDirection::Upload, TransferStates::InProgress);
  insert(&app.state.transfers, vec![ended, waiting, other]).await;

  // late in the evening and past midnight in Tokyo, nine hours ahead
  let lines = ["14:30:00", "15:30:00"].map(|time| PrivateLine {
    at: at(time),
    text: "hello".to_string(),
    inbound: true,
  });
  database(&app.state.messaging)
    .write(move |conn| write_conversation(conn, "alice", &lines, 0))
    .await
    .unwrap();

  // the block at the very time the download ended
  let blocked = |username: &str| {
    Event::UserBlocked(UserBlocked {
      version: 0,
      username: username.to_string(),
      reason: Some("leech".to_string()),
      scopes: vec![BlockScope::Uploads],
      expires_at: None,
      by: "local:admin".to_string(),
    })
  };
  app.state.events.raise_at(blocked("alice"), at("12:00:00"));
  app.state.events.raise_at(blocked("bob"), at("12:30:00"));
  app.state.events.raise_at(
    Event::UserUnblocked(UserUnblocked {
      version: 0,
      username: "alice".to_string(),
      reason: UnblockReason::Expired,
      by: None,
    }),
    at("08:00:00"),
  );

  let tokyo = "/api/v0/users/alice/activity?timeZone=Asia/Tokyo&limit=3";
  eventually("the log holds the block and the unblock", async || {
    app.call("GET", tokyo, None).await.1["total"] == 6
  })
  .await;

  let (status, first) = app.call("GET", tokyo, None).await;
  assert_eq!(status, 200);
  let items: Vec<_> = first["items"]
    .as_array()
    .unwrap()
    .iter()
    .map(told)
    .collect();
  assert_eq!(
    items,
    [
      json!({ "kind": "messages", "at": at("15:30:00"), "day": day.succ_opt(), "count": 1 }),
      json!({ "kind": "messages", "at": at("14:30:00"), "day": day, "count": 1 }),
      json!({ "kind": "blocked", "at": at("12:00:00"), "by": "local:admin", "reason": "leech" }),
    ]
  );
  let next = first["next"].as_str().unwrap();

  let rest = [
    json!({
      "kind": "transfer", "at": at("12:00:00"), "direction": "Download",
      "filename": "@@a\\one.flac", "state": "Completed, Errored",
      "exception": "Connection reset"
    }),
    json!({
      "kind": "transfer", "at": at("09:00:00"), "direction": "Upload",
      "filename": "@@b\\two.flac", "state": "Queued, Locally", "exception": null
    }),
    json!({ "kind": "unblocked", "at": at("08:00:00"), "reason": "expired", "by": null }),
  ];
  let (_, second) = app
    .call("GET", &format!("{tokyo}&before={next}"), None)
    .await;
  let items: Vec<_> = second["items"]
    .as_array()
    .unwrap()
    .iter()
    .map(told)
    .collect();
  assert_eq!(
    items, rest,
    "the download of the block's own time follows it"
  );
  assert_eq!(second["total"], 6);
  assert_eq!(second["next"], Value::Null);

  let (_, skipped) = app
    .call("GET", &format!("{tokyo}&before={next}&offset=1"), None)
    .await;
  let items: Vec<_> = skipped["items"]
    .as_array()
    .unwrap()
    .iter()
    .map(told)
    .collect();
  assert_eq!(items, rest[1..], "the skip counts from the cursor");

  let (_, utc) = app
    .call("GET", "/api/v0/users/alice/activity?limit=1", None)
    .await;
  assert_eq!(utc["total"], 5, "one day of messages in UTC");
  assert_eq!(utc["items"][0]["count"], 2);
  assert_eq!(utc["items"][0]["day"], json!(day));

  for refused in ["timeZone=Mars/Olympus", "before=yesterday"] {
    let uri = format!("/api/v0/users/alice/activity?{refused}");
    assert_eq!(app.call("GET", &uri, None).await.0, 400, "{refused}");
  }
}
