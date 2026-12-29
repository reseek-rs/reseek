//! The events routes: the event log, newest first, and raising a sample event to try scripts
//! with.

use api_types::Page;
use api_types::events::{EventRecord, EventType, EventsQuery, SampleEvent};
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Path, Query};
use super::validate;
use crate::app::AppState;
use crate::http::auth::{Administrator, AnyRole, Authorized};
use reseek_core::error::ServiceError;

/// The events routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list))
    .routes(routes!(raise))
}

/// A page of the event log, newest first, or oldest first from `since`.
#[utoipa::path(
  operation_id = "list_events",
  get, path = "/events", tag = "events", params(EventsQuery),
  responses(
    (status = 200, body = Page<EventRecord>),
    (status = 400, body = api_types::ErrorBody), (status = 401, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn list(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(query): Query<EventsQuery>,
) -> Result<Json<Page<EventRecord>>, ApiError> {
  validate::page_limit(query.limit)?;
  Ok(Json(app.services.events.list(query).await?))
}

/// Raises a sample event of a type, its data made up with every text starting with the body's
/// prefix, or with nothing without a body. It is logged and runs every script that takes it,
/// exactly as a real one does.
#[utoipa::path(
  post, path = "/events/{type}", tag = "events", request_body = Option<SampleEvent>,
  params(("type" = EventType, Path, description = "the event type")),
  responses(
    (status = 201, body = EventRecord), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn raise(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  Path(name): Path<String>,
  body: Option<Json<SampleEvent>>,
) -> Result<Response, ApiError> {
  let event_type = raisable(&name)?;
  let disambiguator = body.map(|Json(sample)| sample.prefix).unwrap_or_default();
  let record = app
    .services
    .events
    .raise_sample(event_type, disambiguator)
    .await?;
  info!(by = admin.principal.subject, event = name, id = %record.id, "sample event raised");
  Ok((StatusCode::CREATED, Json(record)).into_response())
}

/// The event type `name` names, refused when it is unknown. The event log refuses
/// a type it makes no sample of.
fn raisable(name: &str) -> Result<EventType, ServiceError> {
  name.parse().map_err(ServiceError::bad_request)
}

#[cfg(test)]
mod tests {
  use crate::testing::{OUTSIDE, TRUSTED, app, request};
  use reseek_shares::testing::eventually;

  #[tokio::test]
  async fn a_raised_sample_is_logged_and_counted() {
    let app = app(TRUSTED, &[]).await;
    let raised = app
      .send(request(
        "POST",
        "/api/v0/events/noop",
        Some(serde_json::json!({ "prefix": "x" })),
      ))
      .await;
    assert_eq!(raised.status, 201);
    let id = raised.json()["id"].clone();
    assert_eq!(raised.json()["type"], "noop");
    let record = app
      .send(request("POST", "/api/v0/events/scriptRunCompleted", None))
      .await;
    assert_eq!(record.status, 400, "no sample is made of a script run");
    let mut listed = None;
    eventually("the sample logged", async || {
      let answer = app
        .send(request("GET", "/api/v0/events?type=noop,userBlocked", None))
        .await;
      assert_eq!(answer.status, 200);
      let logged = answer.json()["total"] == 1;
      listed = Some(answer);
      logged
    })
    .await;
    assert_eq!(listed.unwrap().json()["items"][0]["id"], id);
  }

  /// The types of the events the log holds, oldest first, once `count` are there.
  async fn logged(app: &crate::testing::TestApp, count: usize) -> Vec<String> {
    let mut types: Vec<String> = Vec::new();
    eventually(&format!("{count} events logged"), async || {
      let listed = app
        .send(request("GET", "/api/v0/events?limit=100", None))
        .await
        .json();
      types = listed["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| record["type"].as_str().unwrap().to_string())
        .collect();
      types.len() >= count
    })
    .await;
    types.reverse();
    types
  }

  #[tokio::test]
  async fn the_api_s_own_actions_each_raise_their_event_once() {
    let app = app(TRUSTED, &[]).await;
    let outside = OUTSIDE;
    let login = |password: &str| {
      request(
        "POST",
        "/api/v0/session",
        Some(serde_json::json!({ "username": "reseek", "password": password })),
      )
    };
    assert_eq!(app.send_from(outside, login("wrong")).await.status, 401);
    let signed_in = app.send_from(outside, login("reseek")).await;
    let cookie = crate::testing::set_cookie(&signed_in.headers, "reseek_session").unwrap();
    let logout = crate::testing::with(
      crate::testing::with(
        request("DELETE", "/api/v0/session", None),
        "cookie",
        &cookie,
      ),
      "origin",
      "http://localhost",
    );
    assert_eq!(app.send_from(outside, logout).await.status, 200);
    let created = app
      .send(request(
        "POST",
        "/api/v0/tokens",
        Some(serde_json::json!({ "name": "script", "role": "readOnly" })),
      ))
      .await
      .json();
    let token = created["token"]["id"].as_str().unwrap().to_string();
    app
      .send(request("DELETE", &format!("/api/v0/tokens/{token}"), None))
      .await;
    let block = serde_json::json!({ "reason": "spam" });
    let blocked = app
      .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
      .await;
    assert!(blocked.status.is_success(), "{:?}", blocked.body);
    let unblocked = app
      .send(request("DELETE", "/api/v0/users/mallory/block", None))
      .await;
    assert!(unblocked.status.is_success(), "{:?}", unblocked.body);
    let types = logged(&app, 7).await;
    assert_eq!(
      types,
      [
        "loginFailed",
        "sessionCreated",
        "sessionRevoked",
        "tokenCreated",
        "tokenRevoked",
        "userBlocked",
        "userUnblocked"
      ]
    );
  }
}
