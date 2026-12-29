//! The country database as the daemon loads it: by its schedule, and at once when the option
//! names another source; and the groups that go by country, as peers are answered.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api_types::jobs::{JobEnding, JobSchedule, ScheduleName};
use chrono::Utc;
use reseek::testing::soulseek::{Server, member};
use reseek::testing::{TRUSTED, TestApp, app, request};
use reseek_config::NOT_SHARED;
use reseek_shares::testing::eventually;
use reseek_uploads::NotQueued;
use reseek_users::testing::country::database;
use serde_json::json;
use soulseek_client::soulseek_proto;
use soulseek_proto::server::{GetPeerAddressResponse, RoomData, UserJoinedRoom, UserStatus};
use soulseek_proto::{RemoteFilename, ServerRequest, ServerResponse, UserPresence};

use crate::support::{REPORTED, edges, from, reported};

/// The configuration naming `source`.
fn config(source: &str) -> String {
  format!("{TRUSTED}[users]\ncountry_database = '{source}'\n")
}

/// Names `source` while the daemon runs.
async fn name_source(app: &TestApp, source: &str) {
  app
    .configure_live(&config(source), "users.country_database")
    .await;
}

async fn card(app: &TestApp) -> JobSchedule {
  let (status, body) = app.call("GET", "/api/v0/jobs/schedules", None).await;
  assert_eq!(status, 200);
  let cards: Vec<JobSchedule> = serde_json::from_value(body).unwrap();
  cards
    .into_iter()
    .find(|card| card.name == ScheduleName::CountryDatabase)
    .unwrap()
}

#[tokio::test]
async fn a_changed_source_is_loaded_at_once_and_a_failed_one_is_tried_again() {
  let app = app(&config("off"), &[]).await;
  let of = || app.state.countries.of("192.0.2.7".parse().unwrap());
  let off = card(&app).await;
  assert_eq!(
    (off.every, off.next_run_at, off.runnable),
    (None, None, false)
  );

  let file = |name: &str, contents: &[u8]| {
    let path = app.dir.path().join(name);
    std::fs::write(&path, contents).unwrap();
    path.to_str().unwrap().to_string()
  };
  let good = file("good.mmdb", &database(&[("192.0.2.0/24", "SE")]));
  let bad = file("bad.mmdb", b"not a database");
  let other = file("other.mmdb", &database(&[("192.0.2.0/24", "NO")]));

  name_source(&app, &good).await;
  eventually("the file loaded", async || of().as_deref() == Some("SE")).await;
  eventually("the run ended", async || {
    card(&app).await.last_ending == Some(JobEnding::Succeeded)
  })
  .await;
  let monthly = card(&app).await;
  assert_eq!(monthly.every.as_deref(), Some("1month"));
  assert!(monthly.next_run_at.unwrap() > Utc::now() + chrono::Duration::days(29));

  name_source(&app, &bad).await;
  eventually("the bad file refused", async || {
    card(&app).await.last_ending == Some(JobEnding::Failed)
  })
  .await;
  assert_eq!(of().as_deref(), Some("SE"), "the database before it stays");
  let retried = card(&app).await.next_run_at.unwrap() - Utc::now();
  assert!(retried > chrono::Duration::minutes(50) && retried < chrono::Duration::minutes(61));

  name_source(&app, &other).await;
  eventually("the other file loaded", async || {
    of().as_deref() == Some("NO")
  })
  .await;
  name_source(&app, "off").await;
  assert_eq!(of(), None);
}

#[tokio::test]
async fn a_countrys_group_goes_by_the_address_asking_and_the_queue_by_the_one_reported() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("country.mmdb");
  std::fs::write(&file, database(&[("192.0.2.0/24", "SE")])).unwrap();
  let groups = "[transfers.upload]\nslots = 4\n\
                [transfers.groups.nordic]\ncountries = [\"se\"]\n\
                upload = { slots = 2 }\n";
  let with = |source: &str| format!("{}{groups}", config(source));
  let app = reseek::testing::soulseek::app(&with(file.to_str().unwrap())).await;
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: [192, 0, 2, 7].into(),
        port: 2234,
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let users = &app.state.users;
  // a buddy, so a request from elsewhere is a stranger's
  app
    .state
    .services
    .users
    .set_buddy("bob", Default::default())
    .await
    .unwrap();
  let edges = edges(&app);
  let slots = async |username: &str, address: &str| {
    reseek_peers::user_info(&edges, username, from(address))
      .await
      .upload_slots
  };
  assert_eq!(users.queue_group("alice"), "default", "not asked about yet");
  assert_eq!(slots("alice", "198.51.100.7").await, 4);
  assert_eq!(slots("alice", "192.0.2.9").await, 2);
  assert_eq!(slots("bob", "192.0.2.9").await, 2, "a stranger there");
  assert_eq!(slots("bob", "198.51.100.7").await, 4);
  assert_eq!(users.queue_group("alice"), "nordic");

  app
    .configure_live(&with("off"), "users.country_database")
    .await;
  assert_eq!(users.queue_group("alice"), "default");
  assert_eq!(slots("alice", "192.0.2.9").await, 4);

  // put in the group by hand, alice is in it wherever she is, once her name is confirmed
  let put = json!({ "groups": ["nordic"] });
  let (status, _) = app
    .call("PUT", "/api/v0/users/alice/groups", Some(put))
    .await;
  assert_eq!(status, 204);
  assert_eq!(users.queue_group("alice"), "nordic");
  assert_eq!(slots("alice", "192.0.2.7").await, 2);
  assert_eq!(slots("alice", "198.51.100.7").await, 4, "not her");
}

#[tokio::test]
async fn a_privileged_user_who_is_blocked_or_in_a_blocked_country_is_refused() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("country.mmdb");
  std::fs::write(&file, database(&[("192.0.2.0/24", "SE")])).unwrap();
  let blocking = "[blocking]\ncountries = [\"se\"]\nrefusal_reason = \"go away\"\n";
  let source = config(file.to_str().unwrap());
  let app = app(&format!("{source}{blocking}"), &[]).await;
  let users = &app.state.users;
  users.privileged_listed(&["pam".to_string(), "pete".to_string()]);
  assert!(users.placement("pam").is_in("privileged"));
  let (status, _) = app
    .call("PUT", "/api/v0/users/pam/block", Some(json!({})))
    .await;
  assert_eq!(status, 200);
  let edges = edges(&app);
  let refused = async |username: &str, address: &str| {
    let file = RemoteFilename::from("Music\\a.mp3");
    match reseek_peers::enqueue_download(&edges, username, from(address), &file).await {
      Err(NotQueued::Refused(reason)) => reason,
      other => panic!("not refused: {other:?}"),
    }
  };
  assert_eq!(refused("pam", "198.51.100.7").await, "go away");
  assert_eq!(refused("pete", "192.0.2.9").await, "go away");
  assert_eq!(
    refused("pete", "198.51.100.7").await,
    NOT_SHARED,
    "not blocked"
  );
}

#[tokio::test]
async fn a_blocked_country_is_refused_only_while_there_is_a_database() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("country.mmdb");
  std::fs::write(&file, database(&[("192.0.2.0/24", "SE")])).unwrap();
  let blocking = "[blocking]\ncountries = [\"se\"]\nrefusal_reason = \"not in {{country}}\"\n";
  let with = |source: &str| format!("{}{blocking}", config(source));
  let app = app(&with(file.to_str().unwrap()), &[]).await;
  let edges = edges(&app);
  let refused = async |address: &str| {
    let file = RemoteFilename::from("Music\\a.mp3");
    match reseek_peers::enqueue_download(&edges, "alice", from(address), &file).await {
      Err(NotQueued::Refused(reason)) => reason,
      other => panic!("not refused: {other:?}"),
    }
  };
  assert_eq!(refused("192.0.2.9").await, "not in SE");
  assert_eq!(refused("198.51.100.7").await, NOT_SHARED, "not blocked");
  let (_, blocked) = app.call("GET", "/api/v0/users/blocked", None).await;
  assert_eq!(blocked["rules"]["countries"], json!(["SE"]));

  app
    .configure_live(&with("off"), "users.country_database")
    .await;
  eventually("the block lifted", async || {
    refused("192.0.2.9").await == NOT_SHARED
  })
  .await;
}

#[tokio::test]
async fn a_request_is_placed_with_one_question_for_an_address_the_server_does_not_have() {
  let asked_for = Arc::new(AtomicUsize::new(0));
  let counted = Arc::clone(&asked_for);
  let groups = "[transfers.groups.nordic]\ncountries = [\"se\"]\n";
  let app = reseek::testing::soulseek::app(&format!("{}{groups}", config("off"))).await;
  let server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      counted.fetch_add(1, Ordering::Relaxed);
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: [0, 0, 0, 0].into(),
        port: 0,
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Offline,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_buddy("bob", Default::default())
    .await
    .unwrap();
  let users = &app.state.users;
  let client = app.state.network.client();
  let before = asked_for.load(Ordering::Relaxed);
  let placement = users
    .placement_from(client, "bob", "192.0.2.9".parse().unwrap())
    .await;
  assert!(!placement.goes_by_name(), "a stranger's");
  assert_eq!(asked_for.load(Ordering::Relaxed) - before, 1);
}

#[tokio::test]
async fn a_user_is_shown_in_their_addresss_country_until_the_server_says_another() {
  let dir = tempfile::tempdir().unwrap();
  let file = dir.path().join("country.mmdb");
  let known = database(&[(&format!("{REPORTED}/32"), "SE")]);
  std::fs::write(&file, known).unwrap();
  let app = reseek::testing::soulseek::app(&config(file.to_str().unwrap())).await;
  let named = |username: &str, country: &str| {
    let mut user = member(username);
    user.country_code = country.into();
    user
  };
  let server = Server::start(move |request| match request {
    ServerRequest::JoinRoom(join) => vec![ServerResponse::JoinRoom(RoomData {
      name: join.room.clone(),
      users: vec![named("alice", ""), named("bob", "NO"), named("carol", "")],
      private: None,
    })],
    request => reported(request),
  })
  .await;
  server.login(&app).await;
  for username in ["alice", "bob"] {
    let (status, _) = app
      .call("PUT", &format!("/api/v0/users/{username}/buddy"), None)
      .await;
    assert_eq!(status, 204);
    reseek_peers::user_info(&edges(&app), username, from(REPORTED)).await;
  }
  let country = async |username: &str| {
    let path = format!("/api/v0/users/{username}/summary");
    let (status, user) = app.call("GET", &path, None).await;
    assert_eq!(status, 200, "{user}");
    user["countryCode"].clone()
  };
  assert_eq!(country("alice").await, "SE");
  assert_eq!(country("bob").await, "SE", "the server said nothing yet");

  let room = Some(json!({ "name": "lobby" }));
  let (status, joined) = app.call("POST", "/api/v0/rooms/joined", room).await;
  assert_eq!(status, 201, "{joined}");
  let expected = json!({ "alice": "SE", "bob": "NO", "carol": null });
  let shown = |users: &serde_json::Value| {
    let users = users.as_array().unwrap().iter();
    let by_name = users.map(|user| {
      let name = user["username"].as_str().unwrap().to_string();
      (name, user["countryCode"].clone())
    });
    serde_json::Value::Object(by_name.collect())
  };
  assert_eq!(shown(&joined["users"]), expected);
  let (_, users) = app
    .call("GET", "/api/v0/rooms/joined/lobby/users", None)
    .await;
  assert_eq!(shown(&users), expected);
  eventually("the server's word kept", async || {
    country("bob").await == "NO"
  })
  .await;
  assert_eq!(country("alice").await, "SE", "a blank takes nothing away");

  let mut stream = app
    .stream_from(
      "127.0.0.1:40000",
      request("GET", "/api/v0/live?topics=rooms", None),
    )
    .await;
  stream.until("hello").await;
  server.send(vec![ServerResponse::UserJoinedRoom(UserJoinedRoom {
    room: "lobby".into(),
    user: member("alice"),
  })]);
  loop {
    let frame = stream.next().await.expect("the join is pushed");
    if frame.data["user"]["username"] == "alice" {
      assert_eq!(frame.data["user"]["countryCode"], "SE");
      break;
    }
  }
}

#[tokio::test]
async fn the_source_is_told_with_when_it_was_refreshed() {
  let app = app(&config("off"), &[]).await;
  let source = async || {
    let (status, body) = app
      .call("GET", "/api/v0/users/country-database", None)
      .await;
    assert_eq!(status, 200);
    (body["source"].clone(), body["refreshedAt"].is_null())
  };
  assert_eq!(source().await, (json!("off"), true));
  let file = app.dir.path().join("country.mmdb");
  std::fs::write(&file, database(&[("192.0.2.0/24", "SE")])).unwrap();
  name_source(&app, file.to_str().unwrap()).await;
  eventually("the file loaded", async || {
    source().await == (json!("file"), false)
  })
  .await;
}
