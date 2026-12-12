//! Searching the stored messages through the API of the in-memory daemon.

use reseek::testing::{TRUSTED, app, request};

#[tokio::test]
async fn a_query_sqlite_cannot_read_is_the_callers_mistake() {
  let app = app(TRUSTED, &[]).await;
  let get = |q: &str| request("GET", &format!("/api/v0/messages/search?q={q}"), None);
  let bad = app.send(get("%22open")).await;
  assert_eq!(bad.status, 400, "{:?}", bad.body);
  assert_eq!(app.send(get("floyd")).await.status, 200);
}
