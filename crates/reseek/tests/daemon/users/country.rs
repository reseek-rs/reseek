//! The country database as the daemon loads it: by its schedule, and at once when the option
//! names another source.

use api_types::jobs::{JobEnding, JobSchedule, ScheduleName};
use chrono::Utc;
use reseek::testing::{TRUSTED, TestApp, app};
use reseek_shares::testing::eventually;
use reseek_users::testing::country::database;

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
