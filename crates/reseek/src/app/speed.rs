//! Switching between the normal and the alternative speed limits, which reaches the global
//! limits, `transfers.db`, the state document, the uploads' buckets and the users' summaries.

use tracing::info;

use super::AppState;
use reseek_core::error::ServiceError;
use reseek_transfer_records::speed;

/// Puts the alternative speed limits in force, or the normal ones, `by` naming who asked: the
/// global limits first, then kept, shown in the state and applied to the uploads' buckets. A
/// database that refuses leaves the pair in force as it was.
pub async fn switch(app: &AppState, alternative: bool, by: &str) -> Result<(), ServiceError> {
  let network = &app.network;
  let _reconfiguring = network.reconfiguring().lock().await;
  let was = app.state.current().alternative_speed_limits;
  let options = app.config.current();
  network.speeds().set(&options.values, alternative);
  if let Err(e) = speed::keep(&app.transfers, alternative).await {
    network.speeds().set(&options.values, was);
    return Err(ServiceError::internal(e));
  }
  app
    .state
    .update(|state| state.alternative_speed_limits = alternative);
  app.uploads.switch_speed_limits(alternative);
  app.users.speed_limits_switched().await;
  info!(by, alternative, "speed limits switched");
  Ok(())
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use crate::testing::{TestApp, app, granted, grants, request};
  use reseek_transfer_records::fixtures::transfer_snapshot;

  /// What the global upload and download buckets grant in 100 ms: 6553 bytes for 64 KiB/s, 1638
  /// for 16, 819 for 8, and `u32::MAX` for no limit. The download bucket is asked as a download
  /// asks it.
  async fn limits(app: &TestApp) -> (u32, u32) {
    let speeds = app.state.network.speeds();
    let (governor, _) = speeds.download_pace().callbacks();
    let download = governor(&transfer_snapshot(), u32::MAX);
    (grants(&speeds.upload()).await, granted(download).await)
  }

  const NONE: u32 = u32::MAX;

  #[tokio::test]
  async fn the_switch_reaches_the_global_limits_and_lasts_across_a_restart() {
    let app = app(
      "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
       [transfers.upload]\nspeed_limit = 64\nalt_speed_limit = 16\n\
       [transfers.download]\nalt_speed_limit = 8\n",
      &[],
    )
    .await;
    assert_eq!(limits(&app).await, (6553, NONE));
    let on = json!({ "alternative": true });
    let answer = app
      .send(request("PUT", "/api/v0/transfers/speed-limits", Some(on)))
      .await;
    assert_eq!(answer.status, 204, "{:?}", answer.body);
    assert!(app.state.state.current().alternative_speed_limits);
    assert_eq!(limits(&app).await, (1638, 819));

    let app = app.restarted(&[]).await;
    assert!(app.state.state.current().alternative_speed_limits);
    assert_eq!(limits(&app).await, (1638, 819));
    let off = json!({ "alternative": false });
    let answer = app
      .send(request("PUT", "/api/v0/transfers/speed-limits", Some(off)))
      .await;
    assert_eq!(answer.status, 204);
    assert_eq!(limits(&app).await, (6553, NONE));
  }

  #[tokio::test]
  async fn a_privileged_users_speed_follows_the_switch() {
    let app = app(
      "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
       [transfers.upload]\nspeed_limit = 64\nalt_speed_limit = 16\n",
      &[],
    )
    .await;
    let now = crate::db::timestamp(chrono::Utc::now());
    app
      .state
      .users
      .database()
      .write(move |conn| {
        conn.execute(
          "INSERT INTO users (username, first_seen_at, last_seen_at, is_privileged) \
           VALUES ('alice', ?1, ?1, 1)",
          [now],
        )
      })
      .await
      .unwrap();
    let speed = async || {
      let (_, summary) = app.call("GET", "/api/v0/users/alice/summary", None).await;
      summary["uploads"]["speedLimit"].clone()
    };
    assert_eq!(speed().await, 64);
    let mut stream = app
      .stream_from(
        "127.0.0.1:1",
        request("GET", "/api/v0/live?topics=users", None),
      )
      .await;
    stream.until("hello").await;
    let on = json!({ "alternative": true });
    let answer = app
      .send(request("PUT", "/api/v0/transfers/speed-limits", Some(on)))
      .await;
    assert_eq!(answer.status, 204);
    let pushed = stream.until("users.updated").await.pop().unwrap();
    assert_eq!(
      (
        &pushed.data["username"],
        &pushed.data["uploads"]["speedLimit"]
      ),
      (&json!("alice"), &json!(16))
    );
    assert_eq!(speed().await, 16, "the summary read before is not kept");
  }

  #[tokio::test]
  async fn a_switch_that_cannot_be_kept_leaves_the_limits_as_they_were() {
    let app = app(
      "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
       [transfers.upload]\nspeed_limit = 64\nalt_speed_limit = 16\n\
       [transfers.download]\nalt_speed_limit = 8\n",
      &[],
    )
    .await;
    app
      .state
      .transfers
      .write(|conn| conn.execute("DROP TABLE speed_limits", []))
      .await
      .unwrap();
    let on = json!({ "alternative": true });
    let answer = app
      .send(request("PUT", "/api/v0/transfers/speed-limits", Some(on)))
      .await;
    assert_eq!(answer.status, 500, "{:?}", answer.body);
    assert!(!app.state.state.current().alternative_speed_limits);
    assert_eq!(limits(&app).await, (6553, NONE));
  }
}
