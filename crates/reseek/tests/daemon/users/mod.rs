//! The users directory and blocking calls through the API, against the in-memory daemon: the
//! listing's filters and sorts, groups, the blocking conflicts, the expiry sweep, imports and
//! forgetting a user.

mod activity;
mod country;
mod watches;

use reseek_shares::testing::{PATIENCE, eventually};
use soulseek_client::soulseek_proto;
use std::sync::Arc;

use api_types::events::{Event, EventType};
use api_types::transfers::TransferDirection;
use api_types::transfers::{TransferOutcome, TransferState};
use api_types::users::blocking::BlockScope;
use api_types::users::{BuddyChange, UserPresence};
use chrono::Utc;
use reseek::testing::{app, request, text_request};
use reseek_config::Slots;
use reseek_transfer_records::fixtures::{Row, insert};
use reseek_users::BlockingService;
use reseek_users::Touch;
use reseek_users::testing;
use serde_json::{Value, json};

const CONFIG: &str = "[soulseek]\nusername = \"me\"\n\
                      [web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
                      [blocking]\nusers = [\"mallory\"]\n\
                      [transfers.groups.friends]\ncolor = \"teal\"\n\
                      [transfers.groups.vip.upload]\nslots = 2\n";

#[tokio::test]
async fn a_block_request_is_checked_before_it_is_made() {
  let app = app(CONFIG, &[]).await;
  for body in [
    json!({ "reason": "x".repeat(501) }),
    json!({ "expiresIn": "1h", "expiresAt": "2099-01-01T00:00:00Z" }),
    json!({ "expiresIn": "soon" }),
    json!({ "expiresAt": "2001-01-01T00:00:00Z" }),
    json!({ "expiresIn": "0s" }),
    json!({ "scopes": ["everything"] }),
    json!({ "scopes": [] }),
  ] {
    let (status, _) = app
      .call("PUT", "/api/v0/users/alice/block", Some(body.clone()))
      .await;
    assert_eq!(status, 400, "{body}");
  }
  let (status, block) = app
    .call(
      "PUT",
      "/api/v0/users/alice/block",
      Some(json!({ "expiresIn": "1h", "scopes": ["downloads"] })),
    )
    .await;
  assert_eq!(status, 200);
  assert_eq!(block["scopes"], json!(["downloads"]));
}

#[tokio::test]
async fn writes_push_the_users_summary_and_forgetting_pushes_the_removal() {
  let app = app(CONFIG, &[]).await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  let (status, _) = app
    .call(
      "PUT",
      "/api/v0/users/alice/notes",
      Some(json!({ "notes": "kind\r\nhelpful\nslow at night" })),
    )
    .await;
  assert_eq!(status, 204);
  let updated = stream.until("users.updated").await.pop().unwrap();
  assert_eq!(updated.data["username"], "alice");
  assert_eq!(
    updated.data["notes"], "kind\nhelpful",
    "the first two lines"
  );
  assert_eq!(
    updated.data["description"],
    json!(null),
    "no info was ever fetched"
  );
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  let removed = stream.until("users.removed").await.pop().unwrap();
  assert_eq!(removed.data, json!({ "username": "alice" }));
}

#[tokio::test]
async fn a_user_named_like_a_route_word_is_addressed_like_any_other() {
  let app = app(CONFIG, &[]).await;
  for name in ["blocked", "cache", "watched", "country-database"] {
    let notes = format!("/api/v0/users/{name}/notes");
    let (status, _) = app
      .call("PUT", &notes, Some(json!({ "notes": "kind" })))
      .await;
    assert_eq!(status, 204, "{name}'s notes");
    let (_, summary) = app
      .call("GET", &format!("/api/v0/users/{name}/summary"), None)
      .await;
    assert_eq!(summary["username"], name);
    let forget = format!("/api/v0/users/{name}");
    let (status, _) = app.call("DELETE", &forget, None).await;
    assert_eq!(status, 204, "{name} forgotten");
  }
}

#[tokio::test]
async fn groups_are_set_per_user_and_moved_or_let_go_together() {
  let app = app(CONFIG, &[]).await;
  let set = async |names: &[&str]| {
    let body = Some(json!({ "groups": names }));
    app.call("PUT", "/api/v0/users/alice/groups", body).await.0
  };
  let groups_of = async || {
    let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
    let names: Vec<String> = summary["groups"]
      .as_array()
      .unwrap()
      .iter()
      .map(|g| g["name"].as_str().unwrap().to_string())
      .collect();
    (names, summary["uploads"].clone())
  };
  assert_eq!(set(&["vip", "nope"]).await, 400, "only a defined group");
  assert_eq!(set(&["default"]).await, 400, "everyone is in it already");
  assert_eq!(set(&["buddies"]).await, 204, "beside its rule");
  assert_eq!(groups_of().await.0, ["buddies"]);
  assert_eq!(set(&["vip"]).await, 204);
  assert_eq!(
    groups_of().await.1,
    json!({ "queueGroup": "vip", "slots": 2, "speedLimitGroup": "default", "speedLimit": null, "limits": [] })
  );
  assert_eq!(set(&["vip", "friends", "vip"]).await, 204);
  let (names, upload) = groups_of().await;
  assert_eq!(names, ["friends", "vip"]);
  assert_eq!(
    upload["queueGroup"], "vip",
    "friends sets nothing, so the slots are still vip's"
  );
  let (_, listed) = app.call("GET", "/api/v0/groups", None).await;
  let summary = |list: &Value| -> Vec<(String, u64, bool)> {
    list["groups"]
      .as_array()
      .unwrap()
      .iter()
      .map(|g| {
        (
          g["name"].as_str().unwrap().to_string(),
          g["members"].as_u64().unwrap(),
          g["defined"].as_bool().unwrap(),
        )
      })
      .collect()
  };
  let row = |name: &str, members: u64, defined: bool| (name.to_string(), members, defined);
  assert_eq!(
    summary(&listed),
    [
      row("privileged", 0, true),
      row("buddies", 0, true),
      row("leechers", 0, true),
      row("friends", 1, true),
      row("vip", 1, true),
      row("default", 1, true),
    ]
  );

  let without_vip = CONFIG.replace("[transfers.groups.vip.upload]\nslots = 2\n", "");
  std::fs::write(app.dir.path().join("config.toml"), without_vip).unwrap();
  app.state.config.reload().await.unwrap();
  let (names, upload) = groups_of().await;
  assert_eq!(
    names,
    ["friends", "vip"],
    "kept, so the page can say it is gone"
  );
  assert_eq!(upload["queueGroup"], "default");
  assert_eq!(
    set(&["vip"]).await,
    204,
    "a gone group the user is in stays"
  );
  assert_eq!(set(&["vip", "gone"]).await, 400);
  let (_, listed) = app.call("GET", "/api/v0/groups", None).await;
  assert_eq!(summary(&listed).last(), Some(&row("vip", 1, false)));

  let moved = Some(json!({ "to": "friends" }));
  let (status, body) = app
    .call("POST", "/api/v0/groups/vip/members/move", moved)
    .await;
  assert_eq!((status, &body["users"]), (200, &json!(1)));
  assert_eq!(groups_of().await.0, ["friends"]);
  let (status, body) = app
    .call("DELETE", "/api/v0/groups/friends/members", None)
    .await;
  assert_eq!((status, &body["users"]), (200, &json!(1)));
  assert!(groups_of().await.0.is_empty());
}

#[tokio::test]
async fn a_group_shows_what_it_blocks_its_members_from() {
  let config = format!(
    "{CONFIG}[transfers]\ngroup_order = [\"vip\", \"quiet\", \"loud\"]\n\
     [transfers.groups.quiet]\nblocked_from = [\"browse\", \"searches\"]\n\
     [transfers.groups.loud]\nblocked_from = [\"uploads\"]\n"
  );
  let app = app(&config, &[]).await;
  let body = Some(json!({ "groups": ["quiet", "friends"] }));
  let (status, _) = app.call("PUT", "/api/v0/users/alice/groups", body).await;
  assert_eq!(status, 204);

  let blocked_from = |groups: &Value| -> Vec<(String, Value)> {
    let groups = groups.as_array().unwrap().iter();
    groups
      .map(|g| (g["name"].as_str().unwrap().into(), g["blockedFrom"].clone()))
      .collect()
  };
  let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
  assert_eq!(
    blocked_from(&summary["groups"]),
    [
      ("quiet".into(), json!(["searches", "browse"])),
      ("friends".into(), json!([])),
    ]
  );
  let (_, listed) = app.call("GET", "/api/v0/groups", None).await;
  let listed = blocked_from(&listed["groups"]);
  assert!(listed.contains(&("loud".into(), json!(["uploads"]))));
  assert!(listed.contains(&("default".into(), json!([]))));

  let (_, blocked) = app.call("GET", "/api/v0/blocks", None).await;
  assert_eq!(blocked["rules"]["groups"], json!(["quiet", "loud"]));
  let (_, blocked) = app
    .call("GET", "/api/v0/blocks?includeConfig=false", None)
    .await;
  assert_eq!(blocked["rules"]["groups"], json!([]));
}

#[tokio::test]
async fn a_group_made_at_run_time_outlasts_a_config_file_change() {
  let app = app(CONFIG, &[]).await;
  // the group editor sends the whole map of groups with the new one in it
  let (_, view) = app.call("GET", "/api/v0/options/view", None).await;
  let mut groups = view["values"]["transfers"]["groups"].clone();
  assert_eq!(groups["friends"]["color"], "teal");
  groups["mates"] = json!({ "color": "pink", "upload": { "slots": 3 } });
  let body = json!({ "set": { "transfers.groups": groups } });
  let (status, answer) = app.call("PATCH", "/api/v0/options", Some(body)).await;
  assert_eq!(status, 200, "{answer}");

  let edited = CONFIG.replace("slots = 2", "slots = 4") + "[transfers.upload]\nslots = 7\n";
  std::fs::write(app.dir.path().join("config.toml"), edited).unwrap();
  app.state.config.reload().await.unwrap();
  let current = app.state.config.current();
  let transfers = &current.values.transfers;
  assert_eq!(transfers.upload.slots, 7);
  let defined = &transfers.groups;
  assert_eq!(
    defined.keys().collect::<Vec<_>>(),
    [
      "buddies",
      "default",
      "friends",
      "leechers",
      "mates",
      "privileged",
      "vip"
    ]
  );
  assert_eq!(defined["mates"].upload.slots, Some(Slots::from(3)));
  assert_eq!(
    defined["mates"].color,
    reseek_config::enums::GroupColor::Pink
  );
  assert_eq!(
    defined["vip"].upload.slots,
    Some(Slots::from(4)),
    "the file's change shows"
  );
  let (_, listed) = app.call("GET", "/api/v0/groups", None).await;
  let mates = listed["groups"]
    .as_array()
    .unwrap()
    .iter()
    .find(|g| g["name"] == "mates")
    .map(|g| g["defined"].clone());
  assert_eq!(mates, Some(json!(true)));
}

#[tokio::test]
async fn a_group_of_countries_lists_the_shares_its_members_by_hand_see() {
  let config = format!(
    "{CONFIG}[transfers.groups.nordic]\ncountries = [\"SE\"]\n\
     [shares.visible_to]\nPrivate = [\"nordic\", \"default\"]\n"
  );
  let app = app(&config, &[]).await;
  let put = Some(json!({ "groups": ["nordic"] }));
  let (status, _) = app.call("PUT", "/api/v0/users/bob/groups", put).await;
  assert_eq!(status, 204);
  assert_eq!(
    app.state.users.sees("bob"),
    std::collections::BTreeSet::from(["nordic".to_string()])
  );
  let (_, listed) = app.call("GET", "/api/v0/groups", None).await;
  let shares = |name: &str| {
    let mut groups = listed["groups"].as_array().unwrap().iter();
    groups.find(|g| g["name"] == name).unwrap()["shares"].clone()
  };
  assert_eq!(shares("nordic"), json!(["Private"]));
  assert_eq!(shares("friends"), json!([]));
  assert_eq!(shares("default"), json!([]), "default shows no one a share");
}

/// Each listed block's user and source.
fn sources(listed: &Value) -> Vec<(&str, &str)> {
  listed["users"]
    .as_array()
    .unwrap()
    .iter()
    .map(|b| {
      (
        b["username"].as_str().unwrap(),
        b["source"].as_str().unwrap(),
      )
    })
    .collect()
}

#[tokio::test]
async fn blocking_ourselves_or_a_configured_block_is_a_conflict() {
  let app = app(CONFIG, &[]).await;
  let (status, _) = app
    .call("PUT", "/api/v0/users/me/block", Some(json!({})))
    .await;
  assert_eq!(status, 409);
  let (status, body) = app
    .call("DELETE", "/api/v0/users/mallory/block", None)
    .await;
  assert_eq!(status, 409);
  assert_eq!(body["error"], "Blocked by the configuration");
  let (status, _) = app.call("DELETE", "/api/v0/users/alice/block", None).await;
  assert_eq!(status, 404);

  let expiring = Some(json!({ "expiresIn": "1h" }));
  let (status, block) = app.call("PUT", "/api/v0/users/alice/block", expiring).await;
  assert_eq!(status, 200);
  assert_eq!(
    block["scopes"],
    json!(["uploads", "searches", "browse", "messages", "rooms"])
  );
  assert_eq!(block["source"], "api");
  assert!(
    app
      .state
      .users
      .is_blocked("alice", None, BlockScope::Messages)
  );
  let (_, listed) = app.call("GET", "/api/v0/blocks", None).await;
  assert_eq!(sources(&listed), [("alice", "api"), ("mallory", "config")]);
  let (_, summary) = app.call("GET", "/api/v0/users/mallory/summary", None).await;
  assert_eq!(summary["block"]["source"], "config");
  let (status, _) = app
    .call("PUT", "/api/v0/users/mallory/block", Some(json!({})))
    .await;
  assert_eq!(status, 200);
  let (_, listed) = app.call("GET", "/api/v0/blocks", None).await;
  assert_eq!(
    sources(&listed),
    [("alice", "api"), ("mallory", "api")],
    "a member we also block is listed once"
  );
  let (status, _) = app.call("DELETE", "/api/v0/users/alice/block", None).await;
  assert_eq!(status, 204);
  assert!(
    !app
      .state
      .users
      .is_blocked("alice", None, BlockScope::Messages)
  );
}

#[tokio::test]
async fn an_import_counts_what_it_added_and_skipped() {
  let app = app(CONFIG, &[]).await;
  app
    .call("PUT", "/api/v0/users/carol/block", Some(json!({})))
    .await;
  let import = text_request(
    "POST",
    "/api/v0/blocks/import",
    "alice\n# spam\nme\ncarol\nbob\n",
  );
  let answer = app.send(import).await;
  assert_eq!(answer.status, 200);
  assert_eq!(answer.json(), json!({ "added": 2, "skipped": 2 }));
  let exported = app.state.users.export().await.unwrap();
  let names: Vec<_> = exported.iter().map(|b| b.username.as_str()).collect();
  assert_eq!(names, ["alice", "bob", "carol"]);

  let blocks = json!([
    { "username": "dave", "reason": "x".repeat(501), "scopes": ["uploads"], "source": "api" },
    { "username": "erin", "reason": "x".repeat(500), "scopes": ["uploads"], "source": "api" },
    { "username": "oscar", "reason": "", "scopes": [], "source": "api" },
  ]);
  let mut import = request("POST", "/api/v0/blocks/import", Some(blocks));
  import
    .headers_mut()
    .insert("content-type", "application/json".parse().unwrap());
  let answer = app.send(import).await;
  assert_eq!(answer.status, 200);
  assert_eq!(
    answer.json(),
    json!({ "added": 1, "skipped": 2 }),
    "a reason over 500 characters and a block of no scope are skipped"
  );
}

#[tokio::test]
async fn a_block_of_no_scope_is_refused() {
  let config = CONFIG.replace("[blocking]\n", "[blocking]\ndefault_scopes = []\n");
  let app = app(&config, &[]).await;
  let (status, _) = app
    .call("PUT", "/api/v0/users/oscar/block", Some(json!({})))
    .await;
  assert_eq!(status, 409, "no scope given and none configured");
  let ours = "/api/v0/blocks?includeConfig=false";
  let (_, blocked) = app.call("GET", ours, None).await;
  assert_eq!(blocked["users"], json!([]));
}

#[tokio::test]
async fn an_import_that_does_not_read_is_logged_without_its_values() {
  let app = app(CONFIG, &[]).await;
  let (logs, _capturing) = reseek::testing::captured_logs();
  let blocks = json!([{ "username": 4815162342_u64 }]);
  let answer = app
    .send(request("POST", "/api/v0/blocks/import", Some(blocks)))
    .await;
  assert_eq!(answer.status, 400);
  let logged = logs.snapshot();
  assert!(
    logged
      .iter()
      .any(|line| line.message.contains("[0].username does not fit")),
    "{logged:?}"
  );
  assert!(
    !logged
      .iter()
      .any(|line| line.message.contains("4815162342")),
    "{logged:?}"
  );
}

#[tokio::test]
async fn forgetting_a_user_drops_their_block_and_purges_their_transfers() {
  let app = app(CONFIG, &[]).await;
  app
    .call("PUT", "/api/v0/users/alice/block", Some(json!({})))
    .await;
  let download = Row::new(
    "alice",
    TransferDirection::Download,
    TransferState::Completed(TransferOutcome::Succeeded),
  );
  insert(&app.state.transfers, vec![download]).await;
  let (status, _) = app
    .call("DELETE", "/api/v0/users/alice?purge=true", None)
    .await;
  assert_eq!(status, 204);
  assert!(
    !app
      .state
      .users
      .is_blocked("alice", None, BlockScope::Uploads)
  );
  let (_, listing) = app.call("GET", "/api/v0/users/alice/transfers", None).await;
  assert_eq!(listing["items"][0]["removed"], true);
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 404);
  let (_, profile) = app.call("GET", "/api/v0/users/alice/profile", None).await;
  assert_eq!(profile["known"], false);
  let refresh = "/api/v0/users/alice/profile?refresh=true";
  let (status, body) = app.call("GET", refresh, None).await;
  assert_eq!(status, 200, "offline, nothing could be asked");
  assert_eq!(body["known"], false);
}

#[tokio::test]
async fn a_buddy_change_keeps_what_it_leaves_out_and_sets_what_they_see() {
  let config =
    format!("{CONFIG}[shares.visible_to]\nRare = [\"buddies\"]\nPrivate = [\"friends\"]\n");
  let app = app(&config, &[]).await;
  let buddy = async |body: Option<Value>| {
    let (status, _) = app.call("PUT", "/api/v0/users/alice/buddy", body).await;
    assert_eq!(status, 204);
    let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
    summary["buddy"].clone()
  };
  let quiet = json!({ "notifyPresence": false });
  assert_eq!(buddy(None).await, quiet, "a new buddy is not followed");
  let buddies = std::collections::BTreeSet::from(["buddies".to_string()]);
  assert_eq!(app.state.users.sees("alice"), buddies);
  assert_eq!(
    buddy(Some(json!({ "notifyPresence": true }))).await,
    json!({ "notifyPresence": true })
  );
  assert_eq!(
    buddy(Some(json!({}))).await,
    json!({ "notifyPresence": true }),
    "left out, kept"
  );
  let (status, _) = app
    .call("PUT", "/api/v0/users/alice/buddy", Some(Value::Null))
    .await;
  assert_eq!(status, 400, "a null body is refused");
  let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
  assert_eq!(summary["buddy"], json!({ "notifyPresence": true }));
  let (status, _) = app.call("PUT", "/api/v0/users/me/buddy", None).await;
  assert_eq!(status, 409, "our own account is no buddy");
  let (status, _) = app.call("DELETE", "/api/v0/users/alice/buddy", None).await;
  assert_eq!(status, 204);
  let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
  assert_eq!(summary["buddy"], Value::Null);
  assert_eq!(buddy(None).await, quiet, "added again from scratch");
  assert!(app.state.users.sees("me").is_empty());
  app
    .state
    .services
    .users
    .set_groups("bob", vec!["vip".into()])
    .await
    .unwrap();
  assert!(
    app.state.users.sees("bob").is_empty(),
    "no share is shown to vip, so nothing is confirmed"
  );
  app
    .state
    .services
    .users
    .set_groups("bob", vec!["vip".into(), "friends".into()])
    .await
    .unwrap();
  assert_eq!(
    app.state.users.sees("bob"),
    std::collections::BTreeSet::from(["friends".to_string()]),
    "only the group a share is shown to"
  );
}

#[tokio::test]
async fn a_buddy_online_across_a_reconnect_is_told_of_no_change() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let (seen, mut received) = tokio::sync::mpsc::unbounded_channel();
  app.state.events.subscribe(
    "test",
    Some(EventType::BuddyPresenceChanged),
    move |record| {
      let seen = seen.clone();
      async move {
        seen.send(record).unwrap();
        Ok(())
      }
    },
  );
  let users = &app.state.users;
  let notify = BuddyChange {
    notify_presence: Some(true),
  };
  app
    .state
    .services
    .users
    .set_buddy("alice", notify)
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![online().1],
    ServerRequest::GetStatus(_) => vec![online().0],
    _ => Vec::new(),
  })
  .await;
  let watched = || async {
    eventually("the buddy was never watched", async || {
      users.is_watched("alice") && !alice_cached(&app).await["status"].is_null()
    })
    .await;
  };
  server.login(&app).await;
  watched().await;
  server.drop_session(&app).await;
  server.login(&app).await;
  watched().await;
  // a change pushed after the login's watch is the first one told
  server.send(vec![alice_is(soulseek_proto::UserPresence::Away).0]);
  let record = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv())
    .await
    .unwrap()
    .unwrap();
  let Event::BuddyPresenceChanged(changed) = &record.event else {
    panic!("{:?}", record.event);
  };
  assert_eq!(
    (changed.previous, changed.presence),
    (UserPresence::Online, UserPresence::Away),
    "online before the reconnect and after it is no change"
  );
}

/// Alice, whose row says she is privileged when `stored`, and of whom nothing was heard in this
/// run, has her status asked, which says the opposite: her summary is pushed with it.
async fn a_status_asked_moves_alice(stored: bool) {
  use soulseek_proto::server::UserStatus;
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: soulseek_proto::UserPresence::Online,
      is_privileged: !stored,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let users = &app.state.users;
  // as written in an earlier run
  let before = Utc::now() - chrono::Duration::days(1);
  let status = Some((UserPresence::Offline, stored));
  testing::earlier_row(users, "alice", before, status).await;
  let summary = || async { app.call("GET", "/api/v0/users/alice/summary", None).await.1 };
  assert_eq!(summary().await["isPrivileged"], stored);
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  users
    .status_of(app.state.network.client(), "alice")
    .await
    .unwrap();
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], !stored);
  assert_eq!(summary().await["isPrivileged"], !stored);
}

#[tokio::test]
async fn a_status_asked_that_grants_or_takes_privileges_pushes_the_users_summary() {
  for stored in [false, true] {
    a_status_asked_moves_alice(stored).await;
  }
}

/// The next summary `stream` pushes.
async fn next_pushed(stream: &mut reseek::testing::Stream) -> Value {
  let pushed = tokio::time::timeout(PATIENCE, stream.until("users.updated"))
    .await
    .expect("no summary was pushed");
  pushed.last().unwrap().data.clone()
}

#[tokio::test]
async fn what_the_server_says_unasked_that_moves_a_users_groups_pushes_their_summary() {
  use soulseek_proto::server::UserStats;

  let app = app(CONFIG, &[]).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  users.privileged_listed(&["alice".to_string()]);
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], true);
  // alice is not watched
  users
    .status_received("alice", UserPresence::Online, false, false)
    .await;
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], false);
  users
    .statistics_received("alice", &UserStats::default(), false)
    .await;
  let groups = next_pushed(&mut stream).await["groups"].clone();
  assert!(
    groups
      .as_array()
      .unwrap()
      .iter()
      .any(|g| g["name"] == "leechers"),
    "{groups}"
  );
  // a presence alone moves no group
  users
    .status_received("alice", UserPresence::Away, false, false)
    .await;
  app
    .state
    .services
    .users
    .set_notes("alice", "kinder".into())
    .await
    .unwrap();
  assert_eq!(next_pushed(&mut stream).await["notes"], "kinder");
}

#[tokio::test]
async fn a_status_asked_of_a_user_without_a_row_pushes_nothing() {
  use soulseek_proto::server::UserStatus;
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: soulseek_proto::UserPresence::Online,
      is_privileged: true,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let users = &app.state.users;
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  users
    .status_of(app.state.network.client(), "bob")
    .await
    .unwrap();
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  assert_eq!(
    next_pushed(&mut stream).await["username"],
    "alice",
    "bob has no row to show"
  );
}

/// The scripted server's word that alice is `presence`, as a status and as the answer to a watch.
fn alice_is(
  presence: soulseek_proto::UserPresence,
) -> (
  soulseek_proto::ServerResponse,
  soulseek_proto::ServerResponse,
) {
  use soulseek_proto::ServerResponse;
  use soulseek_proto::server::{UserStats, UserStatus, WatchUserResponse, WatchedUser};

  let status = ServerResponse::GetStatus(UserStatus {
    username: "alice".into(),
    presence,
    is_privileged: false,
  });
  let watched = ServerResponse::WatchUser(WatchUserResponse {
    username: "alice".into(),
    user: Some(WatchedUser {
      status: presence,
      stats: UserStats::default(),
      country_code: Some(String::new()),
    }),
  });
  (status, watched)
}

/// What `GET /users/alice/profile` answers.
async fn alice(app: &reseek::testing::TestApp) -> Value {
  let (status, profile) = app.call("GET", "/api/v0/users/alice/profile", None).await;
  assert_eq!(status, 200);
  profile
}

// on several threads, as the daemon runs, where the status can be handled before the watch ends
#[tokio::test(flavor = "multi_thread")]
async fn a_buddy_watched_at_login_is_shown_with_the_presence_the_server_gives_then() {
  use soulseek_proto::ServerRequest;

  // the status comes behind the answer to the watch, as our own request's answer, or ahead of
  // it; behind, two tasks race for it, so that order is tried several times
  for ahead in std::iter::repeat_n(false, 7).chain([true]) {
    let app = reseek::testing::soulseek::app(CONFIG).await;
    app
      .state
      .services
      .users
      .set_buddy("alice", Default::default())
      .await
      .unwrap();
    let online = || alice_is(soulseek_proto::UserPresence::Online);
    let server = reseek::testing::soulseek::Server::start(move |request| match request {
      ServerRequest::WatchUser(_) if ahead => vec![online().0, online().1],
      ServerRequest::WatchUser(_) => vec![online().1],
      ServerRequest::GetStatus(_) => vec![online().0],
      _ => Vec::new(),
    })
    .await;
    server.login(&app).await;
    let order = if ahead { "ahead of" } else { "behind" };
    eventually(
      &format!("not shown online with the status {order} the watch's answer"),
      async || alice(&app).await["presence"] == json!(UserPresence::Online),
    )
    .await;
  }
}

#[tokio::test]
async fn a_status_that_moves_a_watched_users_groups_pushes_them_once_with_their_row() {
  use soulseek_proto::server::UserStatus;
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![online().1],
    ServerRequest::GetStatus(_) => vec![online().0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  eventually("the buddy was never watched", async || {
    alice(&app).await["presence"] == "online"
  })
  .await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  // the row took the watch's status before carol's touch is written, so every push the watch
  // made comes before hers
  users.touch("carol", Touch::Transfer).await;
  pushed_before(&mut stream, "alice", "carol").await;
  // alice goes away holding privileges, which moves her into the privileged group
  server.send(vec![ServerResponse::GetStatus(UserStatus {
    username: "alice".into(),
    presence: soulseek_proto::UserPresence::Away,
    is_privileged: true,
  })]);
  let pushed = loop {
    let pushed = next_pushed(&mut stream).await;
    if pushed["username"] == "alice" {
      break pushed;
    }
  };
  assert_eq!(
    (&pushed["presence"], &pushed["isPrivileged"]),
    (&json!("away"), &json!(true)),
    "pushed before her row took the status"
  );
}

#[tokio::test]
async fn a_status_handled_while_a_watched_user_is_forgotten_or_after_makes_no_row() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![online().1],
    ServerRequest::GetStatus(_) => vec![online().0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let watched = || async { app.call("GET", "/api/v0/watches", None).await.1 };
  let within = PATIENCE;
  let pause = || tokio::time::sleep(std::time::Duration::from_millis(10));
  eventually("the buddy was never watched", async || {
    watched().await == json!(["alice"])
  })
  .await;

  // the writer is held, so the forget waits at the row's delete
  let (held, holding) = tokio::sync::oneshot::channel();
  let (release, released) = std::sync::mpsc::channel::<()>();
  let db = users.database().clone();
  let hold = tokio::spawn(async move {
    db.write(move |_| {
      held.send(()).expect("the test waits for the hold");
      released.recv().expect("the test releases the hold");
      Ok(())
    })
    .await
  });
  holding.await.unwrap();
  let meanwhile = async {
    let unwatched = tokio::time::timeout(within, async {
      while watched().await != json!([]) {
        pause().await;
      }
    })
    .await;
    server.send(vec![alice_is(soulseek_proto::UserPresence::Away).0]);
    // the follower keeps the status in the cache before it would touch the row
    let taken = tokio::time::timeout(within, async {
      while alice_cached(&app).await["status"]["presence"] != "away" {
        pause().await;
      }
    })
    .await;
    release.send(()).unwrap();
    (unwatched, taken)
  };
  let ((status, _), (unwatched, taken)) =
    tokio::join!(app.call("DELETE", "/api/v0/users/alice", None), meanwhile);
  hold.await.unwrap().unwrap();
  assert!(unwatched.is_ok(), "still watched while the row was deleted");
  assert!(taken.is_ok(), "the status never reached the cache");
  assert_eq!(status, 204);
  server.send(vec![alice_is(soulseek_proto::UserPresence::Online).0]);
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the forgotten user is in the directory again"
  );
  assert_eq!(watched().await, json!([]));
}

/// What `GET /user-cache` holds of alice.
async fn alice_cached(app: &reseek::testing::TestApp) -> Value {
  let (_, cache) = app.call("GET", "/api/v0/user-cache", None).await;
  let all = cache.as_array().unwrap();
  all
    .iter()
    .find(|user| user["username"] == "alice")
    .unwrap()
    .clone()
}

#[tokio::test]
async fn while_a_new_username_waits_for_the_reconnect_we_are_the_name_logged_in_as() {
  let config = CONFIG.replace("username = \"me\"", "username = \"renamed\"");
  let app = reseek::testing::soulseek::app(&config).await;
  let server = reseek::testing::soulseek::Server::silent().await;
  server.login(&app).await;
  assert_eq!(
    app.state.network.client().username().as_deref(),
    Some(reseek::testing::soulseek::US)
  );
  let (ours, _) = app
    .call("PUT", "/api/v0/users/me/block", Some(json!({})))
    .await;
  assert_eq!(ours, 409, "ourselves");
}

#[tokio::test]
async fn statistics_asked_before_a_watched_user_is_forgotten_and_answered_after_make_no_row() {
  use soulseek_proto::server::{UserStatistics, UserStats};
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  // alice's statistics are answered only when the test says
  let mut server =
    reseek::testing::soulseek::Server::start_scripting_statistics(move |request| match request {
      ServerRequest::WatchUser(_) => vec![online().1],
      ServerRequest::GetStatus(_) => vec![online().0],
      ServerRequest::GetUserStats(asked) if asked.username != "alice" => {
        vec![ServerResponse::GetUserStats(UserStatistics {
          username: asked.username.clone(),
          stats: UserStats::default(),
        })]
      }
      _ => Vec::new(),
    })
    .await;
  server.login(&app).await;
  eventually("the buddy was never watched", async || {
    users.is_watched("alice")
  })
  .await;

  // a presence pushed on its own has her statistics asked for again
  server.send(vec![alice_is(soulseek_proto::UserPresence::Away).0]);
  server
    .received(|request| {
      matches!(request, ServerRequest::GetUserStats(asked) if asked.username == "alice")
        .then_some(())
    })
    .await;
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  assert_eq!(alice(&app).await["known"], false);
  server.send(vec![ServerResponse::GetUserStats(UserStatistics {
    username: "alice".into(),
    stats: UserStats::default(),
  })]);
  // the ask touches her with the answer before it ends, and one more ask reaches the server
  // only once it has ended
  eventually("the statistics asked for again were never taken", async || {
    users.refetch_statistics("alice");
    let again = |request: &ServerRequest| {
      matches!(request, ServerRequest::GetUserStats(asked) if asked.username == "alice")
    };
    server
      .receives(std::time::Duration::from_millis(50), again)
      .await
  })
  .await;
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the forgotten user is in the directory again"
  );
}

#[tokio::test]
async fn a_profile_refresh_answered_after_the_user_is_forgotten_makes_no_row() {
  use soulseek_proto::server::GetPeerAddressResponse;
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  // alice is offline to peers, so her info fails at once, and her status is answered only when
  // the test says
  let mut server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::UNSPECIFIED,
        port: 0,
        obfuscation: None,
      })]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let refreshing = app.call("GET", "/api/v0/users/alice/profile?refresh=true", None);
  let forgetting = async {
    server
      .received(|request| {
        matches!(request, ServerRequest::GetStatus(asked) if asked.username == "alice")
          .then_some(())
      })
      .await;
    let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
    assert_eq!(status, 204);
    server.send(vec![alice_is(soulseek_proto::UserPresence::Online).0]);
  };
  let ((status, _), ()) = tokio::join!(refreshing, forgetting);
  assert_eq!(status, 200);
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the refresh made the forgotten user's row again"
  );
}

/// Alice, who has a row, has her client asked for its info by `GET path`, and is forgotten
/// before it answers; the answer makes her no row.
async fn info_answered_after_alice_is_forgotten_makes_no_row(path: &str) {
  use soulseek_proto::frame::FrameKind;
  use soulseek_proto::peer::UserInfo;
  use soulseek_proto::server::GetPeerAddressResponse;
  use soulseek_proto::{PeerMessage, ServerRequest, ServerResponse};
  use tokio::io::AsyncWriteExt;

  // alice's client, which the daemon dials for her info
  let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = peer.local_addr().unwrap().port();
  let app = reseek::testing::soulseek::app(CONFIG).await;
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: port.into(),
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(_) => vec![alice_is(soulseek_proto::UserPresence::Online).0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let asking = app.call("GET", path, None);
  // her info is answered once she is forgotten
  let forgetting = async {
    let (mut alice_client, _) = peer.accept().await.unwrap();
    let mut buffer = Vec::new();
    let next = reseek::testing::soulseek::next_frame;
    next(&mut alice_client, &mut buffer, FrameKind::Init).await;
    let asked = next(&mut alice_client, &mut buffer, FrameKind::Peer).await;
    assert_eq!(
      PeerMessage::decode(&asked).unwrap(),
      PeerMessage::InfoRequest
    );
    let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
    assert_eq!(status, 204);
    let info = PeerMessage::InfoResponse(UserInfo {
      description: "hello".into(),
      picture: None,
      upload_slots: 1,
      queue_length: 0,
      has_free_upload_slot: true,
      upload_permitted: None,
    });
    alice_client.write_all(&info.encode()).await.unwrap();
    alice_client
  };
  let ((status, _), _alice_client) = tokio::join!(asking, forgetting);
  assert_eq!(status, 200);
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the info made the forgotten user's row again"
  );
}

#[tokio::test]
async fn info_that_comes_after_the_user_is_forgotten_makes_no_row() {
  for path in [
    "/api/v0/users/alice/profile?refresh=true",
    "/api/v0/users/alice/info",
  ] {
    info_answered_after_alice_is_forgotten_makes_no_row(path).await;
  }
}

#[tokio::test]
async fn statistics_asked_for_that_come_after_the_user_is_forgotten_make_no_row() {
  let app = reseek::testing::soulseek::app(CONFIG).await;
  let server = reseek::testing::soulseek::Server::silent().await;
  server.login(&app).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  // the writer is held, so the forget waits at the row's delete and the touches the answer
  // makes queue behind it
  let (held, holding) = tokio::sync::oneshot::channel();
  let (release, released) = std::sync::mpsc::channel::<()>();
  let db = users.database().clone();
  let hold = tokio::spawn(async move {
    db.write(move |_| {
      held.send(()).expect("the test waits for the hold");
      released.recv().expect("the test releases the hold");
      Ok(())
    })
    .await
  });
  holding.await.unwrap();
  let asking = async {
    let asked = users
      .statistics_of(app.state.network.client(), "alice")
      .await;
    release.send(()).unwrap();
    asked
  };
  // the forget is sent to the writer on its first poll, before the statistics are asked for
  let (forgotten, asked) = tokio::join!(app.state.services.users.remove("alice", false), asking);
  hold.await.unwrap().unwrap();
  forgotten.unwrap();
  asked.unwrap();
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the statistics made the forgotten user's row again"
  );
}

#[tokio::test]
async fn a_watch_answered_after_the_user_is_forgotten_watches_and_touches_no_one() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  // the watch the login starts is answered only when the test says
  let mut server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetStatus(_) => vec![online().0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  server
    .received(|request| matches!(request, ServerRequest::WatchUser(_)).then_some(()))
    .await;
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  server.send(vec![online().1]);
  // the watch goes on to unwatch her, or, had it taken her, to ask her status after touching
  // her with its statistics
  server
    .received(|request| {
      let next = match request {
        ServerRequest::UnwatchUser(asked) => &asked.username,
        ServerRequest::GetStatus(asked) => &asked.username,
        _ => return None,
      };
      (next == "alice").then_some(())
    })
    .await;
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the forgotten user is in the directory again"
  );
  assert!(!users.is_watched("alice"));
}

/// The scripted server's answer to a watch of `name`, online.
fn watch_answer(name: &str) -> soulseek_proto::ServerResponse {
  use soulseek_proto::server::{UserStats, WatchUserResponse, WatchedUser};
  soulseek_proto::ServerResponse::WatchUser(WatchUserResponse {
    username: name.into(),
    user: Some(WatchedUser {
      status: soulseek_proto::UserPresence::Online,
      stats: UserStats::default(),
      country_code: Some(String::new()),
    }),
  })
}

#[tokio::test]
async fn a_buddy_forgotten_while_the_login_watches_the_buddies_is_not_watched_or_known() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("aaron", Default::default())
    .await
    .unwrap();
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  app
    .state
    .services
    .users
    .set_buddy("bob", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  // aaron's watch, the first of the login's, is answered only when the test says, and bob's,
  // the last, never
  let mut server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(asked) if asked.username == "alice" => vec![online().1],
    ServerRequest::GetStatus(asked) if asked.username == "alice" => vec![online().0],
    ServerRequest::GetStatus(asked) => {
      vec![soulseek_proto::ServerResponse::GetStatus(
        soulseek_proto::server::UserStatus {
          username: asked.username.clone(),
          presence: soulseek_proto::UserPresence::Online,
          is_privileged: false,
        },
      )]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  server
    .received(|request| {
      matches!(request, ServerRequest::WatchUser(asked) if asked.username == "aaron").then_some(())
    })
    .await;
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  assert_eq!(alice(&app).await["known"], false);
  assert!(users.buddy("alice").is_none());
  server.send(vec![watch_answer("aaron")]);
  // the buddies are watched one after another, so bob's watch is asked for once alice's turn
  // is over
  server
    .received(|request| {
      matches!(request, ServerRequest::WatchUser(asked) if asked.username == "bob").then_some(())
    })
    .await;
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "the forgotten user is in the directory again"
  );
  assert!(!users.is_watched("alice"));
}

/// A daemon whose touches sent so far are all written: the writer takes them in order, so a
/// touch that makes a row of a new name, sent after them and seen in the directory, was written
/// after them.
async fn touches_written(app: &reseek::testing::TestApp) {
  static MARKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
  let marker = format!(
    "marker{}",
    MARKERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
  );
  app.state.users.touch(&marker, Touch::Transfer).await;
  let path = format!("/api/v0/users/{marker}/profile");
  eventually("the touch writer never wrote the marker", async || {
    app.call("GET", &path, None).await.1["known"] == true
  })
  .await;
}

/// A daemon that has handled every client event `server` sent before and written the touches
/// they made.
async fn events_handled(
  app: &reseek::testing::TestApp,
  server: &reseek::testing::soulseek::Server,
) {
  server.sent_handled(app).await;
  touches_written(app).await;
}

/// A logged-in daemon whose conversation with alice is open, she watched and known, then
/// forgotten; the server gives her address as `port` on this host, and her presence as away
/// once the returned flag is set.
async fn alice_messaged_then_forgotten(
  port: u16,
) -> (
  reseek::testing::TestApp,
  reseek::testing::soulseek::Server,
  Arc<std::sync::atomic::AtomicBool>,
) {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let away = Arc::new(std::sync::atomic::AtomicBool::new(false));
  let presence = {
    let away = away.clone();
    move || {
      alice_is(if away.load(std::sync::atomic::Ordering::SeqCst) {
        soulseek_proto::UserPresence::Away
      } else {
        soulseek_proto::UserPresence::Online
      })
    }
  };
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![presence().1],
    ServerRequest::GetStatus(_) => vec![presence().0],
    ServerRequest::GetPeerAddress(asked) => vec![soulseek_proto::ServerResponse::GetPeerAddress(
      soulseek_proto::server::GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: port.into(),
        obfuscation: None,
      },
    )],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  server.send(vec![message_from_alice(7)]);
  let users = &app.state.users;
  eventually("the peer was never watched and known", async || {
    users.is_watched("alice") && alice(&app).await["known"] == true
  })
  .await;
  // the watch's own status and statistics are in the row
  alice_filled_in(&app, UserPresence::Online).await;
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  assert_eq!(alice(&app).await["known"], false);
  assert!(!users.is_watched("alice"));
  (app, server, away)
}

/// A new private message from alice, `id`.
fn message_from_alice(id: u32) -> soulseek_proto::ServerResponse {
  use soulseek_proto::server::PrivateMessageResponse;
  soulseek_proto::ServerResponse::PrivateMessage(PrivateMessageResponse {
    id,
    timestamp: 1_700_000_000,
    username: "alice".into(),
    message: "hi".into(),
    is_new: true,
  })
}

/// Waits until alice is in the directory with `presence` and statistics.
async fn alice_filled_in(app: &reseek::testing::TestApp, presence: UserPresence) {
  eventually("alice was never filled in", async || {
    let profile = alice(app).await;
    profile["known"] == true
      && profile["presence"] == json!(presence)
      && profile["statistics"] != Value::Null
  })
  .await;
}

#[tokio::test]
async fn a_conversation_peer_forgotten_is_not_known_again_after_the_next_login() {
  let (app, server, away) = alice_messaged_then_forgotten(1).await;
  events_handled(&app, &server).await;
  assert_eq!(
    alice(&app).await["known"],
    false,
    "back before the reconnect"
  );
  watched_again(&app, &server, &away).await;
}

#[tokio::test]
async fn a_forgotten_user_who_writes_again_is_known_again_with_their_presence() {
  let (app, server, _) = alice_messaged_then_forgotten(1).await;
  server.send(vec![message_from_alice(8)]);
  alice_filled_in(&app, UserPresence::Online).await;
}

#[tokio::test]
async fn a_forgotten_user_made_a_buddy_again_is_known_again_with_their_presence() {
  let (app, _server, _) = alice_messaged_then_forgotten(1).await;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  alice_filled_in(&app, UserPresence::Online).await;
}

#[tokio::test]
async fn a_forgotten_user_a_download_is_asked_of_is_known_again() {
  use reseek_transfer_records::record::{FileRequest, Group};

  // alice's client takes our connection and says nothing
  let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = peer.local_addr().unwrap().port();
  tokio::spawn(async move {
    let mut held = Vec::new();
    while let Ok((stream, _)) = peer.accept().await {
      held.push(stream);
    }
  });
  let (app, _server, _) = alice_messaged_then_forgotten(port).await;
  let group = Group {
    username: "alice".into(),
    files: vec![FileRequest {
      filename: "@@a\\Album\\01.flac".into(),
      size: 1,
      position: None,
    }],
    destination: None,
    folder: None,
    search_id: None,
  };
  let enqueued = app
    .state
    .downloads
    .enqueue(uuid::Uuid::new_v4(), vec![group], true)
    .await;
  assert!(enqueued[0].is_ok(), "{:?}", enqueued[0].as_ref().err());
  eventually("no row for a download from her", async || {
    alice(&app).await["known"] == true
  })
  .await;
}

/// The daemon of [`alice_messaged_then_forgotten`] after a lost session and a new login, which
/// watches alice again for her open conversation; she is away now, and the watch's statistics
/// and status are written, to no row, before this returns.
async fn alice_forgotten_then_watched_again()
-> (reseek::testing::TestApp, reseek::testing::soulseek::Server) {
  let (app, server, away) = alice_messaged_then_forgotten(1).await;
  watched_again(&app, &server, &away).await;
  (app, server)
}

/// [`alice_forgotten_then_watched_again`] from the daemon `app`, its server and the flag that
/// makes alice away.
async fn watched_again(
  app: &reseek::testing::TestApp,
  server: &reseek::testing::soulseek::Server,
  away: &std::sync::atomic::AtomicBool,
) {
  away.store(true, std::sync::atomic::Ordering::SeqCst);
  server.drop_session(app).await;
  server.login(app).await;
  let users = &app.state.users;
  // the status the watch asks for is kept here, and its touch sent, in one step of the
  // follower, after the watch answer's statistics were sent
  eventually(
    "the open conversation's peer was not watched again at the login",
    async || {
      let cached = users.cached_users();
      let alice = cached.iter().find(|user| user.username == "alice");
      users.is_watched("alice")
        && alice
          .and_then(|alice| alice.status.as_ref())
          .map(|status| status.presence)
          == Some(UserPresence::Away)
    },
  )
  .await;
  touches_written(app).await;
  assert_eq!(
    alice(app).await["known"],
    false,
    "the forgotten user is in the directory again after a reconnect"
  );
}

#[tokio::test]
async fn a_forgotten_peer_watched_again_at_login_who_writes_again_is_filled_in() {
  let (app, server) = alice_forgotten_then_watched_again().await;
  server.send(vec![message_from_alice(8)]);
  alice_filled_in(&app, UserPresence::Away).await;
}

#[tokio::test]
async fn a_forgotten_peer_watched_again_at_login_made_a_buddy_is_filled_in() {
  let (app, _server) = alice_forgotten_then_watched_again().await;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  alice_filled_in(&app, UserPresence::Away).await;
}

#[tokio::test]
async fn a_user_watched_through_the_api_whose_statistics_came_before_the_row_has_them() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  // the status the watch asks for is answered only when the test says
  let mut server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![online().1],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let answer_later = async {
    // the watch answer's statistics are sent before the status is asked for; once they are
    // written, to no row, the status comes, and the watch's reason for the row after it
    server
      .received(|request| matches!(request, ServerRequest::GetStatus(_)).then_some(()))
      .await;
    touches_written(&app).await;
    assert_eq!(alice(&app).await["known"], false);
    server.send(vec![online().0]);
  };
  let ((status, _), ()) = tokio::join!(
    app.call("PUT", "/api/v0/users/alice/watch", None),
    answer_later
  );
  assert_eq!(status, 204);
  eventually("no row for a watch asked by hand", async || {
    alice(&app).await["known"] == true
  })
  .await;
  assert_ne!(alice(&app).await["statistics"], Value::Null);
}

#[tokio::test]
async fn a_buddy_forgotten_online_and_noted_in_a_later_session_has_no_presence() {
  use soulseek_proto::ServerRequest;

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let online = || alice_is(soulseek_proto::UserPresence::Online);
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![online().1],
    ServerRequest::GetStatus(_) => vec![online().0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  alice_filled_in(&app, UserPresence::Online).await;
  let (status, _) = app.call("DELETE", "/api/v0/users/alice", None).await;
  assert_eq!(status, 204);
  server.drop_session(&app).await;
  server.login(&app).await;
  assert!(!users.is_watched("alice"));
  app
    .state
    .services
    .users
    .set_notes("alice", "was online once".into())
    .await
    .unwrap();
  let profile = alice(&app).await;
  assert_eq!(profile["known"], true);
  assert_eq!(profile["presence"], Value::Null, "{profile}");
}

#[tokio::test]
async fn the_privileged_list_does_not_wait_for_the_summaries_it_pushes() {
  let app = app(CONFIG, &[]).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  // alice's summary is being built, so pushing it waits
  let building = testing::hold_summary(users, "alice").await;
  users.privileged_listed(&["alice".to_string()]);
  assert!(
    users.placement("alice").is_in("privileged"),
    "taken at once"
  );
  drop(building);
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], true);
}

#[tokio::test]
async fn a_user_the_next_privileged_list_leaves_out_is_privileged_no_more() {
  let app = app(CONFIG, &[]).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  users.privileged_listed(&["alice".to_string(), "bob".to_string()]);
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], true);
  users.session_ended();
  users.privileged_listed(&["bob".to_string()]);
  assert!(!users.placement("alice").is_in("privileged"));
  assert!(users.placement("bob").is_in("privileged"));
  assert_eq!(next_pushed(&mut stream).await["isPrivileged"], false);
  // a grant names one user and takes nothing from the others
  users.privileges_granted("alice");
  assert!(users.placement("alice").is_in("privileged"));
  assert!(users.placement("bob").is_in("privileged"));
}

/// Whether `summary` shows its user among the leechers.
fn leeches(summary: &Value) -> bool {
  let groups = summary["groups"].as_array().unwrap();
  groups.iter().any(|group| group["name"] == "leechers")
}

/// The summaries `stream` pushes until `marker`'s, which a touch of theirs queued last pushes,
/// those of `username` alone.
async fn pushed_before(
  stream: &mut reseek::testing::Stream,
  username: &str,
  marker: &str,
) -> Vec<Value> {
  let mut pushed = Vec::new();
  loop {
    let summary = next_pushed(stream).await;
    if summary["username"] == marker {
      return pushed;
    }
    if summary["username"] == username {
      pushed.push(summary);
    }
  }
}

/// A daemon logged in to a server where alice, our buddy and so watched, shares plenty and is
/// online, with every push about her so far read from the stream it returns; the server answers
/// a statistics request saying she shares nothing.
async fn alice_watched_sharing() -> (
  reseek::testing::TestApp,
  reseek::testing::soulseek::Server,
  reseek::testing::Stream,
) {
  use soulseek_proto::server::{UserStatistics, UserStats, WatchUserResponse, WatchedUser};
  use soulseek_proto::{ServerRequest, ServerResponse};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let users = &app.state.users;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::WatchUser(_) => vec![ServerResponse::WatchUser(WatchUserResponse {
      username: "alice".into(),
      user: Some(WatchedUser {
        status: soulseek_proto::UserPresence::Online,
        stats: UserStats {
          average_speed: 1000,
          upload_count: 10,
          unknown: 0,
          file_count: 1000,
          directory_count: 100,
        },
        country_code: Some(String::new()),
      }),
    })],
    ServerRequest::GetStatus(_) => vec![alice_is(soulseek_proto::UserPresence::Online).0],
    ServerRequest::GetUserStats(asked) if asked.username == "alice" => {
      vec![ServerResponse::GetUserStats(UserStatistics {
        username: asked.username.clone(),
        stats: UserStats::default(),
      })]
    }
    _ => Vec::new(),
  })
  .await;
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  server.login(&app).await;
  eventually("the buddy was never watched", async || {
    alice(&app).await["presence"] == "online"
  })
  .await;
  // carol's touch is written after every touch of alice's so far
  users.touch("carol", Touch::Transfer).await;
  let before = pushed_before(&mut stream, "alice", "carol").await;
  assert!(before.iter().all(|alice| !leeches(alice)), "{before:?}");
  (app, server, stream)
}

#[tokio::test]
async fn statistics_that_move_a_watched_users_groups_push_them_once() {
  let (app, _server, mut stream) = alice_watched_sharing().await;
  let users = &app.state.users;
  users
    .statistics_of(app.state.network.client(), "alice")
    .await
    .unwrap();
  users.touch("bob", Touch::Transfer).await;
  let pushed = pushed_before(&mut stream, "alice", "bob").await;
  assert_eq!(pushed.len(), 1, "{pushed:?}");
  assert!(leeches(&pushed[0]));
}

#[tokio::test]
async fn a_status_touch_dropped_for_a_full_writer_still_pushes_the_groups_it_moved() {
  let (app, _server, mut stream) = alice_watched_sharing().await;
  let users = &app.state.users;
  // nothing between these yields, so the writer takes none of them meanwhile
  testing::fill_touch_writer(users).await;
  let received = users
    .status_received("alice", UserPresence::Away, true, false)
    .await;
  let touch = Touch::Status {
    presence: UserPresence::Away,
    is_privileged: true,
  };
  users.touch_watched("alice", &received, touch).await;
  users.touch("bob", Touch::Transfer).await;
  let pushed = pushed_before(&mut stream, "alice", "bob").await;
  assert_eq!(pushed.len(), 1, "{pushed:?}");
  assert_eq!(pushed[0]["isPrivileged"], true);
}

#[tokio::test]
async fn a_dropped_touch_of_our_own_asks_reply_still_pushes_what_the_asker_took_first() {
  let (app, _server, mut stream) = alice_watched_sharing().await;
  let users = &app.state.users;
  testing::fill_touch_writer(users).await;
  // the asker takes the reply before the follower takes its event, and leaves the push to it
  let before = testing::reported(users).of("alice").unwrap();
  let moved = testing::status_fetched(users, "alice", UserPresence::Away, true, &before);
  assert!(!moved);
  let received = users
    .status_received("alice", UserPresence::Away, true, true)
    .await;
  let touch = Touch::Status {
    presence: UserPresence::Away,
    is_privileged: true,
  };
  users.touch_watched("alice", &received, touch).await;
  users.touch("bob", Touch::Transfer).await;
  let pushed = pushed_before(&mut stream, "alice", "bob").await;
  assert_eq!(pushed.len(), 1, "{pushed:?}");
  assert_eq!(pushed[0]["isPrivileged"], true);
}

#[tokio::test]
async fn a_profile_refresh_pushes_the_users_summary_once() {
  use soulseek_proto::frame::FrameKind;
  use soulseek_proto::peer::UserInfo;
  use soulseek_proto::server::{GetPeerAddressResponse, UserStatistics, UserStats, UserStatus};
  use soulseek_proto::{PeerMessage, ServerRequest, ServerResponse};
  use tokio::io::AsyncWriteExt;

  // alice's client, which the daemon dials for her info
  let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = peer.local_addr().unwrap().port();
  let app = reseek::testing::soulseek::app(CONFIG).await;
  // the refresh finds her privileged and sharing nothing, both of which move her groups
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: port.into(),
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(asked) if asked.username == "alice" => {
      vec![ServerResponse::GetStatus(UserStatus {
        username: asked.username.clone(),
        presence: soulseek_proto::UserPresence::Online,
        is_privileged: true,
      })]
    }
    ServerRequest::GetUserStats(asked) if asked.username == "alice" => {
      vec![ServerResponse::GetUserStats(UserStatistics {
        username: asked.username.clone(),
        stats: UserStats::default(),
      })]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let mut stream = app
    .stream_from(
      "127.0.0.1:1",
      request("GET", "/api/v0/live?topics=users", None),
    )
    .await;
  stream.until("hello").await;
  app
    .state
    .services
    .users
    .set_notes("carol", "marker".into())
    .await
    .unwrap();
  pushed_before(&mut stream, "alice", "carol").await;
  let refreshing = app.call("GET", "/api/v0/users/alice/profile?refresh=true", None);
  let answering = async {
    let (mut alice_client, _) = peer.accept().await.unwrap();
    let mut buffer = Vec::new();
    let next = reseek::testing::soulseek::next_frame;
    next(&mut alice_client, &mut buffer, FrameKind::Init).await;
    next(&mut alice_client, &mut buffer, FrameKind::Peer).await;
    let info = PeerMessage::InfoResponse(UserInfo {
      description: "hello".into(),
      picture: None,
      upload_slots: 1,
      queue_length: 0,
      has_free_upload_slot: true,
      upload_permitted: None,
    });
    alice_client.write_all(&info.encode()).await.unwrap();
    alice_client
  };
  let ((status, _), _alice_client) = tokio::join!(refreshing, answering);
  assert_eq!(status, 200);
  app
    .state
    .services
    .users
    .set_notes("bob", "marker".into())
    .await
    .unwrap();
  let pushed = pushed_before(&mut stream, "alice", "bob").await;
  assert_eq!(pushed.len(), 1, "{pushed:?}");
  let alice = &pushed[0];
  assert_eq!(
    (&alice["isPrivileged"], &alice["description"]),
    (&json!(true), &json!("hello"))
  );
  assert!(leeches(alice));
}

#[tokio::test]
async fn a_watched_buddys_status_lost_with_client_events_is_asked_again() {
  use soulseek_proto::ServerRequest;
  use std::sync::atomic::{AtomicBool, Ordering};

  let app = reseek::testing::soulseek::app(CONFIG).await;
  let (seen, mut received) = tokio::sync::mpsc::unbounded_channel();
  app.state.events.subscribe(
    "test",
    Some(EventType::BuddyPresenceChanged),
    move |record| {
      let seen = seen.clone();
      async move {
        seen.send(record).unwrap();
        Ok(())
      }
    },
  );
  let users = &app.state.users;
  let notify = BuddyChange {
    notify_presence: Some(true),
  };
  app
    .state
    .services
    .users
    .set_buddy("alice", notify)
    .await
    .unwrap();
  let gone = Arc::new(AtomicBool::new(false));
  let offline = gone.clone();
  let presence = move || {
    if offline.load(Ordering::SeqCst) {
      soulseek_proto::UserPresence::Offline
    } else {
      soulseek_proto::UserPresence::Online
    }
  };
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(_) => vec![alice_is(presence()).1],
    ServerRequest::GetStatus(_) => vec![alice_is(presence()).0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  eventually("the buddy was never watched", async || {
    alice(&app).await["presence"] == "online"
  })
  .await;
  // she went offline, and the status saying so was among the events lost
  gone.store(true, Ordering::SeqCst);
  users.read_presence_again();
  let record = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv())
    .await
    .expect("her move was never told")
    .unwrap();
  let Event::BuddyPresenceChanged(changed) = &record.event else {
    panic!("{:?}", record.event);
  };
  assert_eq!(
    (changed.previous, changed.presence),
    (UserPresence::Online, UserPresence::Offline)
  );
  eventually("her row never took the status asked again", async || {
    alice(&app).await["presence"] == "offline"
  })
  .await;
}

#[tokio::test]
async fn info_of_minus_one_for_slots_and_queue_is_null() {
  use soulseek_proto::frame::FrameKind;
  use soulseek_proto::peer::UserInfo;
  use soulseek_proto::server::GetPeerAddressResponse;
  use soulseek_proto::{PeerMessage, ServerRequest, ServerResponse};
  use tokio::io::AsyncWriteExt;

  let peer = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = peer.local_addr().unwrap().port();
  let app = reseek::testing::soulseek::app(CONFIG).await;
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: port.into(),
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(_) => vec![alice_is(soulseek_proto::UserPresence::Online).0],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_notes("alice", "kind".into())
    .await
    .unwrap();
  let asking = app.call("GET", "/api/v0/users/alice/info", None);
  let answering = async {
    let (mut alice_client, _) = peer.accept().await.unwrap();
    let mut buffer = Vec::new();
    let next = reseek::testing::soulseek::next_frame;
    next(&mut alice_client, &mut buffer, FrameKind::Init).await;
    next(&mut alice_client, &mut buffer, FrameKind::Peer).await;
    let info = PeerMessage::InfoResponse(UserInfo {
      description: "hello".into(),
      picture: None,
      upload_slots: u32::MAX,
      queue_length: u32::MAX,
      has_free_upload_slot: false,
      upload_permitted: None,
    });
    alice_client.write_all(&info.encode()).await.unwrap();
    alice_client
  };
  let ((status, body), _alice_client) = tokio::join!(asking, answering);
  assert_eq!(status, 200);
  assert_eq!(body["uploadSlots"], Value::Null);
  assert_eq!(body["queueLength"], Value::Null);
  let stored = &alice(&app).await["info"];
  assert_eq!(stored["uploadSlots"], Value::Null);
  assert_eq!(stored["queueLength"], Value::Null);
}
