//! The router as a whole: the committed document is current, every route answers, every route
//! takes its least role, and requests are checked before any service is asked.
use axum::http::Method;
use serde_json::{Value, json};

use crate::testing::routes::{CONFIG, KEY, Operation, answer, in_order, probe};
use crate::testing::{app, request, with};

#[test]
fn the_committed_openapi_document_is_current() {
  let generated = crate::api::openapi().to_pretty_json().unwrap() + "\n";
  let problems = invalid(&serde_json::from_str(&generated).unwrap());
  assert!(problems.is_empty(), "{problems:#?}");
  let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../api/openapi.json");
  let committed = std::fs::read_to_string(path).unwrap_or_default();
  assert!(
    committed == generated,
    "api/openapi.json does not match the handlers; run `just api`"
  );
}

/// What makes `document` unusable to a type generator: a `$ref` to a schema it does not list,
/// an `operationId` two operations share, and a nullable reference whose description sits on
/// its reference arm, where generated types leave it out.
fn invalid(document: &Value) -> Vec<String> {
  /// Walks `value`, found at the JSON pointer `at`, collecting each `$ref` into `found` and the
  /// problem of each nullable reference that keeps its description in its `oneOf` into `buried`.
  fn refs<'a>(value: &'a Value, at: &str, found: &mut Vec<&'a str>, buried: &mut Vec<String>) {
    match value {
      Value::Object(entries) => {
        if let Some(arms) = entries.get("oneOf").and_then(Value::as_array) {
          let nullable = arms.iter().any(|arm| arm["type"] == "null");
          if nullable && arms.iter().any(|arm| arm.get("description").is_some()) {
            buried.push(format!("{at} keeps its description inside its oneOf"));
          }
        }
        for (key, v) in entries {
          match (key.as_str(), v) {
            ("$ref", Value::String(target)) => found.push(target),
            _ => refs(v, &format!("{at}/{key}"), found, buried),
          }
        }
      }
      Value::Array(items) => {
        for (index, v) in items.iter().enumerate() {
          refs(v, &format!("{at}/{index}"), found, buried);
        }
      }
      _ => {}
    }
  }
  let mut found = Vec::new();
  let mut problems = Vec::new();
  refs(document, "", &mut found, &mut problems);
  let schemas = &document["components"]["schemas"];
  for target in found {
    let listed = target
      .strip_prefix("#/components/schemas/")
      .is_some_and(|name| schemas.get(name).is_some());
    if !listed {
      problems.push(format!("{target} is not in the document"));
    }
  }
  let mut ids = std::collections::BTreeMap::<&str, Vec<String>>::new();
  let paths = document["paths"].as_object().into_iter().flatten();
  for (path, item) in paths {
    for (method, operation) in item.as_object().into_iter().flatten() {
      if let Some(id) = operation["operationId"].as_str() {
        ids.entry(id).or_default().push(format!("{method} {path}"));
      }
    }
  }
  for (id, operations) in ids {
    if operations.len() > 1 {
      problems.push(format!("operationId {id} names {}", operations.join(", ")));
    }
  }
  problems
}

#[tokio::test]
async fn every_route_is_answered() {
  let app = app(CONFIG, &[]).await;
  let operations = in_order();
  assert!(operations.len() > 150, "{} operations", operations.len());
  for operation in &operations {
    let answer = answer(&app, operation).await;
    // a HEAD answer never has a body, so its 404 for a missing file looks like no route; its
    // GET twin is checked on its own
    let unrouted_404 =
      answer.status == 404 && answer.body.is_empty() && operation.method != Method::HEAD;
    let routed = answer.status != 405 && !unrouted_404;
    assert!(routed, "{operation:?} is not routed: {}", answer.status);
  }
}

#[tokio::test]
async fn each_route_takes_its_least_role() {
  let keys = "[web.authentication.api_keys.viewer]\nkey = \"viewer-key-0123456789\"\n\
              role = \"readonly\"\n[web.authentication.api_keys.editor]\n\
              key = \"editor-key-0123456789\"\nrole = \"readwrite\"\n";
  let app = app(&format!("{CONFIG}{keys}"), &[]).await;
  let roles = ["viewer-key-0123456789", "editor-key-0123456789", KEY];
  let (read, write, admin) = (0, 1, 2);
  let sample = [
    (Method::GET, "/api/v0/searches", read),
    (Method::POST, "/api/v0/searches", write),
    (Method::DELETE, "/api/v0/searches/{id}", write),
    (Method::GET, "/api/v0/transfers/downloads", read),
    (Method::POST, "/api/v0/transfers/downloads/jobs", write),
    (
      Method::DELETE,
      "/api/v0/transfers/uploads/all/completed",
      write,
    ),
    (
      Method::POST,
      "/api/v0/transfers/uploads/{username}/{id}/bump",
      admin,
    ),
    // messaging alice comes before the block of alice below refuses it
    (Method::GET, "/api/v0/conversations", read),
    (
      Method::POST,
      "/api/v0/conversations/{username}/messages",
      write,
    ),
    (Method::GET, "/api/v0/users/{username}/browse", read),
    (Method::POST, "/api/v0/users/{username}/directory", read),
    (Method::PUT, "/api/v0/users/{username}/groups", write),
    (Method::GET, "/api/v0/groups", read),
    (Method::GET, "/api/v0/groups/{name}/answers", read),
    (Method::GET, "/api/v0/groups/{name}/picture", read),
    (Method::GET, "/api/v0/users/country-database", read),
    (Method::DELETE, "/api/v0/groups/{name}/members", write),
    (Method::DELETE, "/api/v0/users/{username}", admin),
    (Method::GET, "/api/v0/users/blocked", read),
    (Method::PUT, "/api/v0/users/{username}/block", write),
    (Method::POST, "/api/v0/users/blocked/import", admin),
    (Method::GET, "/api/v0/chat/pins", read),
    (Method::PUT, "/api/v0/chat/pins", write),
    (Method::GET, "/api/v0/rooms/joined", read),
    (Method::POST, "/api/v0/rooms/joined", write),
    (Method::GET, "/api/v0/messages/search", read),
    (Method::GET, "/api/v0/shares", read),
    (Method::GET, "/api/v0/profile", read),
    (Method::GET, "/api/v0/profile/preview/{username}", read),
    (Method::PUT, "/api/v0/application/password", admin),
    (Method::POST, "/api/v0/shares/scan", write),
    (Method::GET, "/api/v0/shares/folders", admin),
    (Method::GET, "/api/v0/files/{root}/directories", read),
    (Method::DELETE, "/api/v0/files/{root}/files/{path}", write),
    (
      Method::POST,
      "/api/v0/files/{root}/files/{path}/analysis",
      write,
    ),
    (Method::DELETE, "/api/v0/analysis/jobs", write),
    (Method::GET, "/api/v0/jobs", read),
    (Method::GET, "/api/v0/jobs/schedules", read),
    (Method::GET, "/api/v0/jobs/{id}", read),
    (Method::POST, "/api/v0/jobs/{id}/cancel", write),
    (Method::POST, "/api/v0/jobs/{id}/pause", write),
    (Method::DELETE, "/api/v0/jobs", write),
    (Method::POST, "/api/v0/jobs/schedules/{name}/run", write),
    (Method::GET, "/api/v0/searches/wishlist", read),
    (Method::POST, "/api/v0/searches/wishlist", write),
    (Method::GET, "/api/v0/transfers/downloads/queue", read),
    (Method::POST, "/api/v0/transfers/downloads/queue", write),
    (Method::POST, "/api/v0/transfers/uploads/{username}", write),
    (Method::GET, "/api/v0/events", read),
    (Method::GET, "/api/v0/activity", read),
    (Method::POST, "/api/v0/events/{type}", admin),
    (
      Method::GET,
      "/api/v0/telemetry/reports/transfers/summary",
      read,
    ),
    (Method::GET, "/api/v0/options", read),
    (Method::GET, "/api/v0/options/view", admin),
    (Method::GET, "/api/v0/server", read),
    (Method::POST, "/api/v0/server/connect", write),
    (Method::GET, "/api/v0/logs/live", admin),
    (Method::GET, "/api/v0/relay/agents", read),
    (Method::DELETE, "/api/v0/relay/agents/{name}", admin),
  ];
  for (method, route, least) in sample {
    let operation = Operation {
      method,
      route: route.to_string(),
    };
    let anonymous = app.send_from("192.0.2.1:1", probe(&operation)).await;
    assert_eq!(anonymous.status, 401, "{operation:?} without a credential");
    for (role, key) in roles.iter().enumerate() {
      let keyed = with(probe(&operation), "x-api-key", key);
      let status = app.send_from("192.0.2.1:1", keyed).await.status;
      if role < least {
        assert_eq!(status, 403, "{operation:?} with role {role}");
      } else {
        assert!(
          status != 401 && status != 403,
          "{operation:?} with role {role}: {status}"
        );
      }
    }
  }
  let force = |key: &str| {
    with(
      request(
        "GET",
        "/api/v0/application/version/latest?refresh=true",
        None,
      ),
      "x-api-key",
      key,
    )
  };
  assert_eq!(
    app
      .send_from("192.0.2.1:1", force(roles[read]))
      .await
      .status,
    403
  );
  assert_eq!(
    app
      .send_from("192.0.2.1:1", force(roles[write]))
      .await
      .status,
    200,
    "a development build is not checked and answers its version"
  );
}

#[tokio::test]
async fn requests_are_checked_before_any_service_is_asked() {
  let app = app(CONFIG, &[]).await;
  let job = |extra: Value| {
    let mut group = json!({ "username": "alice", "files": [{ "filename": "a\\b", "size": 1 }] });
    group
      .as_object_mut()
      .unwrap()
      .extend(extra.as_object().unwrap().clone());
    json!({ "groups": [group] })
  };
  let histogram = "/api/v0/telemetry/reports/transfers/histogram";
  let leaderboard = "/api/v0/telemetry/reports/transfers/leaderboard";
  let cases: Vec<(&str, String, Option<Value>, u16)> = vec![
    ("GET", "/api/v0/searches/not-a-uuid".into(), None, 400),
    (
      "GET",
      "/api/v0/searches/{00000000-0000-4000-8000-000000000001}".into(),
      None,
      404,
    ),
    (
      "GET",
      "/api/v0/searches/0000000000004000800000000000000a".into(),
      None,
      404,
    ),
    (
      "POST",
      "/api/v0/searches".into(),
      Some(json!({ "searchText": "animals", "searchTimeout": "20s" })),
      409,
    ),
    (
      "POST",
      "/api/v0/searches".into(),
      Some(json!({ "searchText": "animals", "id": "" })),
      400,
    ),
    (
      "POST",
      "/api/v0/transfers/downloads/jobs".into(),
      Some(job(json!({ "searchId": "" }))),
      400,
    ),
    (
      "POST",
      "/api/v0/transfers/downloads/jobs".into(),
      Some(job(json!({ "destination": "/srv" }))),
      400,
    ),
    (
      "POST",
      "/api/v0/transfers/downloads/jobs".into(),
      Some(job(json!({}))),
      200,
    ),
    (
      "GET",
      "/api/v0/transfers/downloads/alice/42".into(),
      None,
      400,
    ),
    (
      "GET",
      "/api/v0/transfers/downloads/list?state=Failed".into(),
      None,
      400,
    ),
    (
      "GET",
      "/api/v0/transfers/downloads/list?state=failed&state=queuedRemotely".into(),
      None,
      200,
    ),
    ("GET", "/api/v0/users?presence=Online".into(), None, 400),
    (
      "GET",
      "/api/v0/users/alice/browse?username=".into(),
      None,
      400,
    ),
    (
      "PUT",
      "/api/v0/users/alice/groups".into(),
      Some(json!({ "groups": ["friends"] })),
      400,
    ),
    (
      "PUT",
      "/api/v0/users/alice/block".into(),
      Some(json!({ "expiresIn": "1h", "expiresAt": "2030-01-01T00:00:00Z" })),
      400,
    ),
    (
      "PUT",
      "/api/v0/users/alice/block".into(),
      Some(json!({ "scopes": ["everything"] })),
      400,
    ),
    (
      "PUT",
      "/api/v0/chat/pins".into(),
      Some(json!([{ "kind": "user", "name": "server" }])),
      400,
    ),
    (
      "PUT",
      "/api/v0/chat/pins".into(),
      Some(json!([
        { "kind": "room", "name": "jazz" },
        { "kind": "room", "name": "jazz" }
      ])),
      400,
    ),
    (
      "PUT",
      "/api/v0/chat/pins".into(),
      Some(json!([{ "kind": "user", "name": "a".repeat(501) }])),
      400,
    ),
    (
      "PUT",
      "/api/v0/chat/pins".into(),
      Some(json!(
        (0..101)
          .map(|n| json!({ "kind": "room", "name": format!("room{n}") }))
          .collect::<Vec<_>>()
      )),
      400,
    ),
    (
      "POST",
      "/api/v0/rooms/joined".into(),
      Some(json!("indie")),
      400,
    ),
    (
      "POST",
      "/api/v0/rooms/joined".into(),
      Some(json!({ "name": "indie", "private": true })),
      409,
    ),
    (
      "POST",
      "/api/v0/rooms/joined/indie/messages".into(),
      Some(json!({ "message": "" })),
      400,
    ),
    (
      "POST",
      "/api/v0/conversations/server/messages".into(),
      Some(json!({ "message": "hi" })),
      400,
    ),
    (
      "POST",
      "/api/v0/conversations/alice/messages/seven/acknowledge".into(),
      None,
      400,
    ),
    (
      "GET",
      "/api/v0/files/elsewhere/directories".into(),
      None,
      404,
    ),
    (
      "GET",
      "/api/v0/files/downloads/directories/%2Fw%3D%3D".into(),
      None,
      400,
    ),
    (
      "POST",
      "/api/v0/server/disconnect".into(),
      Some(Value::Null),
      400,
    ),
    ("GET", "/api/v0/events?type=Bogus".into(), None, 400),
    ("POST", "/api/v0/events/Any".into(), None, 400),
    ("GET", "/api/v0/live?reopen=maybe".into(), None, 400),
    (
      "GET",
      format!("{leaderboard}?direction=download&sort=totalBytes&order=asc"),
      None,
      200,
    ),
    (
      "GET",
      format!("{leaderboard}?direction=download&sort=totalbytes"),
      None,
      400,
    ),
    (
      "GET",
      format!("{leaderboard}?direction=download&order=ASC"),
      None,
      400,
    ),
    (
      "GET",
      format!("{leaderboard}?direction=Download"),
      None,
      400,
    ),
    ("GET", format!("{histogram}?buckets=0"), None, 400),
    (
      "POST",
      "/api/v0/relay/controller/shares/not-a-token".into(),
      None,
      400,
    ),
  ];
  for (method, uri, body, status) in cases {
    let mut sent = request(method, &uri, body);
    if uri.starts_with("/api/v0/relay/") {
      sent = with(sent, "x-api-key", KEY);
    }
    let answer = app.send(sent).await;
    assert_eq!(answer.status, status, "{method} {uri}: {:?}", answer.body);
    if status == 400 {
      assert!(answer.json()["error"].is_string(), "{method} {uri}");
    }
  }
  let mut wrong_type = request("POST", "/api/v0/searches", None);
  *wrong_type.body_mut() = axum::body::Body::from("{\"searchText\":\"x\"}");
  let wrong_type = with(wrong_type, "content-type", "text/plain");
  assert_eq!(app.send(wrong_type).await.status, 415);
  // past axum's default body limit of 2 MB
  let too_large = json!({ "searchText": "x".repeat(3 << 20) });
  let answer = app
    .send(request("POST", "/api/v0/searches", Some(too_large)))
    .await;
  assert_eq!(answer.status, 413);
  assert!(answer.json()["error"].is_string());
}

#[tokio::test]
async fn a_method_a_route_does_not_take_is_answered_405_with_an_error_body() {
  let app = app(CONFIG, &[]).await;
  let answer = app.send(request("DELETE", "/api/v0/activity", None)).await;
  assert_eq!(answer.status, 405);
  assert!(answer.json()["error"].is_string(), "{:?}", answer.body);
  let allow = answer.headers.get("allow").and_then(|v| v.to_str().ok());
  assert_eq!(allow, Some("GET,HEAD"));
}

#[tokio::test]
async fn a_transfer_listing_takes_every_state_and_refuses_one_it_does_not_know() {
  use api_types::transfers::{TransferState, TransferStateCategory};

  let app = app(CONFIG, &[]).await;
  let names: Vec<&str> = TransferStateCategory::ALL
    .map(TransferStateCategory::as_str)
    .into_iter()
    .chain(TransferState::ALL.map(TransferState::as_str))
    .collect();
  for direction in ["downloads", "uploads"] {
    let uri = format!("/api/v0/transfers/{direction}/list?state=failed&state=Bogus");
    let answer = app.send(request("GET", &uri, None)).await;
    assert_eq!(answer.status, 400, "{uri}");
    let body = answer.json();
    assert!(body["error"].is_string(), "{uri}");
    let detail = body["detail"].as_str().unwrap_or_default();
    assert!(detail.contains("`Bogus`"), "{detail}");
    for name in &names {
      let value: String = form_urlencoded::byte_serialize(name.as_bytes()).collect();
      let uri = format!("/api/v0/transfers/{direction}/list?state={value}");
      assert_eq!(
        app.send(request("GET", &uri, None)).await.status,
        200,
        "{uri}"
      );
    }
  }
}

/// The paged lists, which answer a page and its total and share the page sizes.
const PAGED: [&str; 10] = [
  "/api/v0/events",
  "/api/v0/users",
  "/api/v0/users/{username}/transfers",
  "/api/v0/users/{username}/activity",
  "/api/v0/messages/search",
  "/api/v0/analysis",
  "/api/v0/telemetry/reports/transfers/directories",
  "/api/v0/telemetry/reports/transfers/exceptions",
  "/api/v0/telemetry/reports/transfers/exceptions/pareto",
  "/api/v0/telemetry/reports/transfers/leaderboard",
];

#[test]
fn every_paged_list_documents_the_page_sizes_it_takes() {
  use api_types::paging::{LIMIT, LIMIT_MAX};

  let document = serde_json::to_value(crate::api::openapi()).unwrap();
  for path in PAGED {
    let limit = document["paths"][path]["get"]["parameters"]
      .as_array()
      .unwrap()
      .iter()
      .find(|parameter| parameter["name"] == "limit")
      .unwrap();
    assert_eq!(limit["schema"]["default"], LIMIT, "{path}");
    assert_eq!(limit["schema"]["maximum"], LIMIT_MAX, "{path}");
  }
}

/// Every `GET` that takes a `limit`, with the bounds its parameter declares and the other
/// parameters it requires filled in.
fn limited(document: &Value) -> Vec<(String, u64, u64)> {
  let mut found = Vec::new();
  for (path, operations) in document["paths"].as_object().unwrap() {
    let Some(parameters) = operations["get"]["parameters"].as_array() else {
      continue;
    };
    let Some(limit) = parameters.iter().find(|p| p["name"] == "limit") else {
      continue;
    };
    let schema = &limit["schema"];
    assert!(
      schema["default"].is_u64(),
      "{path} declares no default limit"
    );
    let (Some(minimum), Some(maximum)) = (schema["minimum"].as_u64(), schema["maximum"].as_u64())
    else {
      panic!("{path} declares no bounds of its limit: {schema}");
    };
    let required: Vec<String> = parameters
      .iter()
      .filter(|p| p["in"] == "query" && p["required"] == true)
      .map(|p| match p["name"].as_str().unwrap() {
        "direction" => "direction=upload".to_string(),
        "q" => "q=x".to_string(),
        other => panic!("{path} requires {other}, which the test has no value for"),
      })
      .collect();
    let uri = path
      .replace("{username}", "alice")
      .replace("{roomName}", "indie");
    let query = required.join("&");
    found.push((format!("{uri}?{query}"), minimum, maximum));
  }
  found
}

#[test]
fn every_limit_declares_its_default_and_bounds() {
  let document = serde_json::to_value(crate::api::openapi()).unwrap();
  let limited = limited(&document);
  assert!(limited.len() > 10, "{limited:?}");
  for (uri, minimum, _) in &limited {
    assert_eq!(*minimum, 1, "{uri}");
  }
}

#[tokio::test]
async fn every_limit_refuses_what_it_declares_out_of_bounds() {
  let app = app(CONFIG, &[]).await;
  let document = serde_json::to_value(crate::api::openapi()).unwrap();
  for (uri, minimum, maximum) in limited(&document) {
    for (limit, refused) in [
      (minimum - 1, true),
      (minimum, false),
      (maximum, false),
      (maximum + 1, true),
    ] {
      let uri = format!("{uri}&limit={limit}");
      let status = app.send(request("GET", &uri, None)).await.status;
      assert_eq!(status == 400, refused, "{uri} answered {status}");
    }
  }
}

#[tokio::test]
async fn a_paged_list_answers_its_items_and_their_total() {
  let app = app(CONFIG, &[]).await;
  let document = serde_json::to_value(crate::api::openapi()).unwrap();
  let limited = limited(&document);
  for path in PAGED {
    let path = path.replace("{username}", "alice");
    let (uri, ..) = limited
      .iter()
      .find(|(uri, ..)| uri.split_once('?').is_some_and(|(at, _)| at == path))
      .unwrap_or_else(|| panic!("{path} takes no limit"));
    let answer = app.send(request("GET", uri, None)).await;
    assert_eq!(answer.status, 200, "{uri}: {:?}", answer.body);
    let body = answer.json();
    assert!(body["items"].is_array(), "{uri}: {body}");
    assert!(body["total"].is_u64(), "{uri}: {body}");
  }
}
