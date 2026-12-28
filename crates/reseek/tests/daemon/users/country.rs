//! The country database as the daemon loads it: by its schedule, and at once when the option
//! names another source; and the groups that go by country, as peers are answered.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api_types::jobs::{JobEnding, JobSchedule, ScheduleName};
use chrono::Utc;
use reseek::testing::{TRUSTED, TestApp, app};
use reseek_shares::testing::eventually;
use reseek_users::testing::country::database;
use serde_json::json;
use soulseek_client::soulseek_proto;
use soulseek_proto::server::{GetPeerAddressResponse, UserStatus};
use soulseek_proto::{ServerRequest, ServerResponse, UserPresence};

use crate::support::{edges, from};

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
                [transfers.groups.user_defined.nordic]\ncountries = [\"se\"]\n\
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

  let put = json!({ "groups": ["nordic"] });
  let (status, _) = app
    .call("PUT", "/api/v0/users/alice/groups", Some(put))
    .await;
  assert_eq!(status, 400);

  app
    .configure_live(&with("off"), "users.country_database")
    .await;
  assert_eq!(users.queue_group("alice"), "default");
  assert_eq!(slots("alice", "192.0.2.9").await, 4);
}

#[tokio::test]
async fn a_request_is_placed_with_one_question_for_an_address_the_server_does_not_have() {
  let asked_for = Arc::new(AtomicUsize::new(0));
  let counted = Arc::clone(&asked_for);
  let groups = "[transfers.groups.user_defined.nordic]\ncountries = [\"se\"]\n";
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
