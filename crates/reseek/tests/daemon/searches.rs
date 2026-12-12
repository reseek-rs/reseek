//! The searches we start, against the in-memory daemon: a search refused while logged out is
//! kept ended, the token a search is sent under, the bound on searches running at once, a list
//! with a row it cannot read, and a wishlist turn the client refuses.

use std::future::{Future, poll_fn};
use std::task::Poll;
use std::time::Duration;

use api_types::jobs::JobEnding;
use chrono::Utc;
use reseek::searches::testing::ENDING;
use reseek::testing::soulseek::{self, Server};
use reseek::testing::{TRUSTED, app, request};
use reseek_shares::db::timestamp;
use rusqlite::params;
use serde_json::json;
use soulseek_client::soulseek_proto::ServerRequest;
use uuid::Uuid;

#[tokio::test]
async fn a_search_refused_offline_is_kept_ended_and_its_id_stays_taken() {
  let app = app(TRUSTED, &[]).await;
  let id = "00000000-0000-4000-8000-0000000000aa";
  let start = || {
    request(
      "POST",
      "/api/v0/searches",
      Some(json!({ "id": id, "searchText": "pink  floyd -live" })),
    )
  };
  let refused = app.send(start()).await;
  assert_eq!(refused.status, 409, "Not logged in");
  assert!(
    refused.json()["error"]
      .as_str()
      .unwrap()
      .contains("must be connected and logged in")
  );
  let kept = app
    .send(request("GET", &format!("/api/v0/searches/{id}"), None))
    .await
    .json();
  assert_eq!(kept["state"], "Completed, Errored");
  assert_eq!(kept["searchText"], "pink floyd -live");
  assert_eq!(kept["endedAt"], kept["startedAt"]);
  assert_eq!(app.send(start()).await.status, 409, "the id is taken");

  let responses = app
    .send(request(
      "GET",
      &format!("/api/v0/searches/{id}/responses"),
      None,
    ))
    .await;
  assert_eq!(responses.status, 200);
  assert_eq!(responses.json(), json!([]), "none were ever stored");
  let cancel = request("PUT", &format!("/api/v0/searches/{id}"), None);
  assert_eq!(app.send(cancel).await.status, 304, "it ended already");
  let delete = || request("DELETE", &format!("/api/v0/searches/{id}"), None);
  assert_eq!(app.send(delete()).await.status, 204);
  assert_eq!(app.send(delete()).await.status, 404);
  let gone = request("PUT", &format!("/api/v0/searches/{id}"), None);
  assert_eq!(app.send(gone).await.status, 404);
}

#[tokio::test]
async fn a_search_keeps_the_token_the_client_sends_it_under_from_its_start() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  let mut sent = async || {
    server
      .received(|request| match request {
        ServerRequest::FileSearch(search) => Some(search.token),
        _ => None,
      })
      .await
  };
  let start = |id: Uuid| {
    let body = json!({ "id": id, "searchText": "pink floyd", "searchTimeout": 60_000 });
    request("POST", "/api/v0/searches", Some(body))
  };
  let stored = async |id: Uuid| {
    app
      .send(request("GET", &format!("/api/v0/searches/{id}"), None))
      .await
      .json()["token"]
      .clone()
  };

  let answered = Uuid::new_v4();
  let started = app.send(start(answered)).await;
  assert_eq!(started.status, 200);
  let token = sent().await;
  assert_eq!(started.json()["token"], token);
  assert_eq!(stored(answered).await, token);

  // a request dropped once the search is handed to the client, before the client took it
  let dropped = Uuid::new_v4();
  let mut post = Box::pin(app.send(start(dropped)));
  let handed = tokio::time::timeout(Duration::from_secs(10), async {
    loop {
      let ended = poll_fn(|cx| Poll::Ready(post.as_mut().poll(cx).is_ready())).await;
      assert!(!ended, "the request ended before it could be dropped");
      if app.state.searches.is_running(dropped) {
        return;
      }
      tokio::task::yield_now().await;
    }
  })
  .await;
  assert!(handed.is_ok(), "the search was never handed to the client");
  drop(post);
  let token = sent().await;
  assert_eq!(stored(dropped).await, token);
}

#[tokio::test]
async fn a_search_past_the_bound_waits_queued_until_a_slot_frees_or_the_session_ends() {
  let config = format!("{TRUSTED}[soulseek.search]\nmax_concurrent = 1\n");
  let app = soulseek::app(&config).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  let start = async |text: &str| {
    let id = Uuid::new_v4();
    let body = json!({ "id": id, "searchText": text, "searchTimeout": 60_000 });
    let started = app
      .send(request("POST", "/api/v0/searches", Some(body)))
      .await;
    assert_eq!(started.status, 200, "{:?}", started.body);
    (id, started.json()["state"].clone())
  };
  let state = async |id: Uuid| {
    app
      .send(request("GET", &format!("/api/v0/searches/{id}"), None))
      .await
      .json()["state"]
      .clone()
  };
  let sent = |request: &ServerRequest| match request {
    ServerRequest::FileSearch(search) => Some(search.query.clone()),
    _ => None,
  };
  let any_sent = |request: &ServerRequest| matches!(request, ServerRequest::FileSearch(_));

  let (first, _) = start("first one").await;
  assert_eq!(server.received(sent).await, "first one");
  let (second, told) = start("second one").await;
  assert_eq!(told, "Queued");
  assert!(
    !server.receives(Duration::from_millis(500), any_sent).await,
    "the second waits for the first"
  );
  assert_eq!(state(second).await, "Queued");
  let cancel = request("PUT", &format!("/api/v0/searches/{first}"), None);
  assert_eq!(app.send(cancel).await.status, 200);
  assert_eq!(server.received(sent).await, "second one");

  // one waiting when the session ends ends with it, though its slot is not freed by the end
  let cancel = request("PUT", &format!("/api/v0/searches/{second}"), None);
  assert_eq!(app.send(cancel).await.status, 200);
  let _held = app.state.searches.hold_slot().await;
  let (third, _) = start("third one").await;
  server.drop_session(&app).await;
  let ended = tokio::time::timeout(Duration::from_secs(5), async {
    while state(third).await != "Completed, Errored" {
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await;
  assert!(ended.is_ok(), "{}", state(third).await);
}

#[tokio::test]
async fn a_search_waiting_for_a_slot_is_cancelled_at_once_and_never_sent() {
  let config = format!("{TRUSTED}[soulseek.search]\nmax_concurrent = 1\n");
  let app = soulseek::app(&config).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  let start = async |text: &str| {
    let id = Uuid::new_v4();
    let body = json!({ "id": id, "searchText": text, "searchTimeout": 60_000 });
    let started = app
      .send(request("POST", "/api/v0/searches", Some(body)))
      .await;
    assert_eq!(started.status, 200, "{:?}", started.body);
    id
  };
  let sent = |request: &ServerRequest| match request {
    ServerRequest::FileSearch(search) => Some(search.query.clone()),
    _ => None,
  };
  start("first one").await;
  assert_eq!(server.received(sent).await, "first one");
  let waiting = start("second one").await;
  let before = tokio::time::Instant::now();
  let cancel = request("PUT", &format!("/api/v0/searches/{waiting}"), None);
  assert_eq!(app.send(cancel).await.status, 200);
  assert!(
    before.elapsed() < ENDING,
    "the cancel waited the search out"
  );
  // the end is written once the search's task has seen the cancel
  let state = async || {
    app
      .send(request("GET", &format!("/api/v0/searches/{waiting}"), None))
      .await
      .json()["state"]
      .clone()
  };
  let ended = tokio::time::timeout(ENDING, async {
    while state().await != "Completed, Cancelled" {
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await;
  assert!(ended.is_ok(), "{}", state().await);
  let any_sent = |request: &ServerRequest| matches!(request, ServerRequest::FileSearch(_));
  assert!(!server.sent_by_now(&app, any_sent).await);
}

#[tokio::test]
async fn the_list_answers_with_the_other_searches_when_one_row_holds_an_unknown_state() {
  let app = app(TRUSTED, &[]).await;
  let known = "00000000-0000-4000-8000-0000000000aa";
  let odd = "00000000-0000-4000-8000-0000000000bb";
  for id in [known, odd] {
    let start = json!({ "id": id, "searchText": "pink floyd" });
    let refused = app
      .send(request("POST", "/api/v0/searches", Some(start)))
      .await;
    assert_eq!(
      refused.status, 409,
      "kept ended, since we are not logged in"
    );
  }
  // completed without a way it ended, which nothing writes
  app
    .state
    .searches
    .database()
    .write(move |conn| conn.execute("UPDATE searches SET state = 4 WHERE id = ?1", [odd]))
    .await
    .unwrap();
  let listed = app.send(request("GET", "/api/v0/searches", None)).await;
  assert_eq!(listed.status, 200, "{:?}", listed.body);
  let listed = listed.json();
  let ids: Vec<&str> = listed
    .as_array()
    .unwrap()
    .iter()
    .filter_map(|search| search["id"].as_str())
    .collect();
  assert!(ids.contains(&known), "{ids:?}");
}

#[tokio::test]
async fn text_with_nothing_to_send_is_refused_and_a_failed_turn_leaves_its_item_unsearched() {
  let app = soulseek::app("").await;
  let searches = app.state.searches.clone();
  assert!(searches.add_wish("-live").await.is_err());
  assert!(searches.add_wish("a b").await.is_err());
  let server = Server::silent().await;
  server.login(&app).await;
  // an item the client refuses to search, written past the check
  let at = timestamp(Utc::now());
  searches
    .database()
    .write(move |conn| {
      conn.execute(
        "INSERT INTO wishlist (id, search_text, added_at) VALUES (?1, 'a b', ?2)",
        params![Uuid::new_v4().to_string(), at],
      )
    })
    .await
    .unwrap();
  let outcome = searches.wishlist_turn().await;
  assert_eq!(outcome.ending, JobEnding::Failed);
  let items = searches.wishlist().await.unwrap();
  assert_eq!(items[0].last_searched_at, None);
}
