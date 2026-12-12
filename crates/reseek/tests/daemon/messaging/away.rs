//! Going away on our own with nobody at the UI, and what holds it off, against the in-memory
//! daemon.

use std::time::Duration;

use reseek::testing::{Stream, TestApp, app, request, with};

const TRUSTED: &str = "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n";

/// A daemon whose away comes after `auto_away` of 300 ms, and the stream of a script watching
/// our status, which counts as nobody at the UI.
async fn watched() -> (TestApp, Stream) {
  let config = format!(
    "{TRUSTED}[web.authentication.api_keys.script]\nkey = \"script-key-0123456789\"\n\
     role = \"readonly\"\n[chat]\nauto_away = \"300ms\"\n"
  );
  let app = app(&config, &[]).await;
  let script = script_from(&app, "10.0.0.1:40000").await;
  (app, script)
}

/// A stream of the script's, opened from `from`.
async fn script_from(app: &TestApp, from: &str) -> Stream {
  let opened = request("GET", "/api/v0/live?topics=application", None);
  app
    .stream_from(from, with(opened, "x-api-key", "script-key-0123456789"))
    .await
}

/// Reads `stream` until it shows us as `wanted`.
async fn shown(stream: &mut Stream, wanted: &str) {
  loop {
    let frame = stream.until("application.state").await.pop().unwrap();
    if frame.data["user"]["status"] == wanted {
      return;
    }
  }
}

/// Sets our status by request, which is not someone at the UI: only an open event stream is.
async fn set(app: &TestApp, status: &str) {
  let body = serde_json::json!({ "status": status });
  let set = request("PUT", "/api/v0/application/status", Some(body));
  assert_eq!(app.send_from("127.0.0.1:40000", set).await.status, 204);
}

/// The stream of someone at the UI, open once it greeted.
async fn person(app: &TestApp) -> Stream {
  let opened = request("GET", "/api/v0/live?topics=application", None);
  let mut stream = app.stream_from("127.0.0.1:40000", opened).await;
  stream.until("hello").await;
  stream
}

#[tokio::test(start_paused = true)]
async fn nobody_at_the_ui_sets_away_until_someone_opens_it() {
  let (app, mut script) = watched().await;
  shown(&mut script, "Away").await;
  let _someone = person(&app).await;
  shown(&mut script, "Online").await;
}

#[tokio::test(start_paused = true)]
async fn streams_of_scripts_opening_and_closing_do_not_hold_off_away() {
  let (app, mut script) = watched().await;
  // another script opens a stream and closes it, again and again, well within the wait
  let churn = async {
    loop {
      drop(script_from(&app, "10.0.0.2:40000").await);
      tokio::time::sleep(Duration::from_millis(50)).await;
    }
  };
  tokio::select! {
    () = shown(&mut script, "Away") => {}
    () = churn => unreachable!("the churn runs until away"),
  }
}

// paused time runs the timers in order: the wait runs out while we are away by hand, before
// the test sets us online
#[tokio::test(start_paused = true)]
async fn ending_an_away_set_by_hand_with_nobody_at_the_ui_waits_again() {
  let (app, mut script) = watched().await;
  // the wait armed at the start runs out first, so the test takes that away as its first step
  shown(&mut script, "Away").await;
  let someone = person(&app).await;
  shown(&mut script, "Online").await;
  set(&app, "Away").await;
  shown(&mut script, "Away").await;
  drop(someone);
  tokio::time::sleep(Duration::from_millis(600)).await;
  set(&app, "Online").await;
  shown(&mut script, "Online").await;
  shown(&mut script, "Away").await;
}

#[tokio::test(start_paused = true)]
async fn a_script_setting_us_online_again_and_again_does_not_hold_off_away() {
  let (app, mut script) = watched().await;
  shown(&mut script, "Away").await;
  let someone = person(&app).await;
  shown(&mut script, "Online").await;
  drop(someone);
  // a period that does not divide the 300 ms wait, so no set falls on the tick it runs out
  let again = async {
    loop {
      set(&app, "Online").await;
      tokio::time::sleep(Duration::from_millis(70)).await;
    }
  };
  tokio::select! {
    () = shown(&mut script, "Away") => {}
    () = again => unreachable!("setting goes on until away"),
  }
}
