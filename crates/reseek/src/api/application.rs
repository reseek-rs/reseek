//! The application routes: the state document, the version and the release check, shutting
//! down and restarting, the connection to the Soulseek server, our away status, and the log.
//! Diagnostics that the API document leaves out are here too.

use api_types::application::{
  ApplicationVersion, Connecting, DatabaseFile, DisconnectReason, StatusChange, VersionLatestQuery,
};
use api_types::auth::Role;
use api_types::files::ContentQuery;
use api_types::logs::LogRecord;
use api_types::state::{Release, ServerState, State as StateDocument, VersionInfo};
use api_types::transfers::DebugTransfers;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Response, StatusCode};
use axum::routing::{get, post};
use reseek_core::body::Streamed;
use tracing::{info, warn};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::error::ApiError;
use super::extract::{Json, Path, Query};
use super::files::content_request;
use crate::app::AppState;
use crate::http::auth::{Administrator, AnyRole, Authorized, ReadWrite, require_interactive};
use reseek_core::error::ServiceError;
use reseek_network::Connected;

/// The application routes in the API document.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(get_state))
    .routes(routes!(shut_down))
    .routes(routes!(restart))
    .routes(routes!(get_version))
    .routes(routes!(get_latest_version))
    .routes(routes!(get_release))
    .routes(routes!(get_server))
    .routes(routes!(connect))
    .routes(routes!(disconnect))
    .routes(routes!(set_status))
    .routes(routes!(get_live_logs))
    .routes(routes!(get_log_files))
    .routes(routes!(get_log_file))
    .routes(routes!(get_databases))
    .routes(routes!(vacuum_database))
}

/// The diagnostic routes, which the API document leaves out.
pub fn hidden() -> Router<AppState> {
  Router::new()
    .route("/application/gc", post(collect_garbage))
    .route("/application/dump", get(dump))
    .route("/debug/transfers", get(debug_transfers))
}

/// The application state: the version, the server connection, our user, shares, rooms and
/// what waits for a restart or a reconnect.
#[utoipa::path(
  get, path = "/application", tag = "application",
  responses((status = 200, body = StateDocument), (status = 401, body = api_types::ErrorBody))
)]
async fn get_state(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<StateDocument> {
  Json(StateDocument::clone(&app.state.current()))
}

/// Stops the daemon in order and exits. Needs someone at the UI, not an API key.
#[utoipa::path(
  post, path = "/application/shutdown", tag = "application",
  responses(
    (status = 204, description = "stopping"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody)
  )
)]
async fn shut_down(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
) -> Result<StatusCode, ApiError> {
  require_interactive(&admin.principal)?;
  info!(by = admin.principal.subject, "shutdown asked for");
  app.shutdown.cancel();
  Ok(StatusCode::NO_CONTENT)
}

/// Stops the daemon in order and exits so it starts again: with code 75 for a supervisor such
/// as systemd to restart it, or by starting itself again when it runs unsupervised. Needs
/// someone at the UI, not an API key.
#[utoipa::path(
  post, path = "/application/restart", tag = "application",
  responses(
    (status = 204, description = "restarting"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody)
  )
)]
async fn restart(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
) -> Result<StatusCode, ApiError> {
  require_interactive(&admin.principal)?;
  info!(by = admin.principal.subject, "restart asked for");
  app.request_restart();
  Ok(StatusCode::NO_CONTENT)
}

/// The running version.
#[utoipa::path(
  get, path = "/application/version", tag = "application",
  responses(
    (status = 200, body = ApplicationVersion), (status = 401, body = api_types::ErrorBody)
  )
)]
async fn get_version(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<ApplicationVersion> {
  Json(ApplicationVersion {
    version: app.state.current().version.current.clone(),
  })
}

/// The running version and the newest release the last check found. `refresh` checks now,
/// which takes the ReadWrite role.
#[utoipa::path(
  get, path = "/application/version/latest", tag = "application", params(VersionLatestQuery),
  responses(
    (status = 200, body = VersionInfo), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 502, body = api_types::ErrorBody)
  )
)]
async fn get_latest_version(
  State(app): State<AppState>,
  caller: Authorized<AnyRole>,
  Query(query): Query<VersionLatestQuery>,
) -> Result<Json<VersionInfo>, ApiError> {
  if !query.refresh {
    return Ok(Json(app.state.current().version.clone()));
  }
  if caller.principal.role < Role::ReadWrite {
    return Err(
      ServiceError::forbidden("Checking for a release requires the ReadWrite role").into(),
    );
  }
  Ok(Json(app.services.application.check_version().await?))
}

/// The latest release with its notes, as the last check of the release feed found it.
#[utoipa::path(
  get, path = "/application/release", tag = "application",
  responses(
    (status = 200, body = Release), (status = 401, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody)
  )
)]
async fn get_release(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Result<Json<Release>, ApiError> {
  match app.releases.release() {
    Some(release) => Ok(Json(release)),
    None => Err(ServiceError::not_found("No release was read yet").into()),
  }
}

/// The connection to the Soulseek server.
#[utoipa::path(
  get, path = "/server", tag = "server",
  responses((status = 200, body = ServerState), (status = 401, body = api_types::ErrorBody))
)]
async fn get_server(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<ServerState> {
  Json(app.state.current().server.clone())
}

/// Connects to the Soulseek server and keeps reconnecting. When the client was trying already,
/// it starts over at once.
#[utoipa::path(
  post, path = "/server/connect", tag = "server",
  responses(
    (status = 200, body = Connecting), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody)
  )
)]
async fn connect(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
) -> Result<Json<Connecting>, ApiError> {
  let connected = app.services.application.connect().await?;
  info!(
    by = caller.principal.subject,
    ?connected,
    "connect asked for"
  );
  Ok(Json(Connecting {
    restarted: matches!(connected, Connected::Restarted),
  }))
}

/// Disconnects from the Soulseek server and stops reconnecting, saying why when the body gives
/// a reason.
#[utoipa::path(
  post, path = "/server/disconnect", tag = "server", request_body = Option<DisconnectReason>,
  responses(
    (status = 204, description = "disconnected"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody)
  )
)]
async fn disconnect(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  reason: Option<Json<DisconnectReason>>,
) -> Result<StatusCode, ApiError> {
  let reason = reason.map(|Json(DisconnectReason { reason })| reason);
  info!(
    by = caller.principal.subject,
    reason = reason.as_deref(),
    "disconnect asked for"
  );
  app.services.application.disconnect(reason).await?;
  Ok(StatusCode::NO_CONTENT)
}

/// Sets us online or away, as other users see us; away lasts until it is set back. The server
/// is told at once while logged in, else at the next login.
#[utoipa::path(
  put, path = "/application/status", tag = "application", request_body = StatusChange,
  responses(
    (status = 204, description = "set"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody)
  )
)]
async fn set_status(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Json(change): Json<StatusChange>,
) -> Result<StatusCode, ApiError> {
  app
    .services
    .messaging
    .set_status(change.status, &caller.principal.subject)
    .await?;
  Ok(StatusCode::NO_CONTENT)
}

/// The database files with their sizes on disk; empty while the databases are in memory.
#[utoipa::path(
  get, path = "/application/data", tag = "application",
  responses(
    (status = 200, body = Vec<DatabaseFile>), (status = 401, body = api_types::ErrorBody)
  )
)]
async fn get_databases(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Result<Json<Vec<DatabaseFile>>, ApiError> {
  Ok(Json(app.services.application.databases().await?))
}

/// Rebuilds a database file without its free pages, then empties its write-ahead log into
/// it, as a maintenance job of its own; answers once the job has ended.
#[utoipa::path(
  post, path = "/application/data/{name}/vacuum", tag = "application",
  params(("name" = String, Path, description = "the database's name, as the listing gives it")),
  responses(
    (status = 204, description = "vacuumed"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody)
  )
)]
async fn vacuum_database(
  State(app): State<AppState>,
  _admin: Authorized<Administrator>,
  Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
  crate::app::maintenance::vacuum_one(&app, &name).await?;
  Ok(StatusCode::NO_CONTENT)
}

/// The latest log records kept in memory, oldest first.
#[utoipa::path(
  get, path = "/logs/live", tag = "logs",
  responses(
    (status = 200, body = Vec<LogRecord>), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody)
  )
)]
async fn get_live_logs(
  State(app): State<AppState>,
  _admin: Authorized<Administrator>,
) -> Json<Vec<LogRecord>> {
  Json(app.logs.snapshot())
}

/// The log files.
#[utoipa::path(
  get, path = "/logs/files", tag = "logs",
  responses(
    (status = 200, body = Vec<api_types::files::FilesystemFile>),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn get_log_files(
  State(app): State<AppState>,
  _admin: Authorized<Administrator>,
) -> Result<Json<Vec<api_types::files::FilesystemFile>>, ApiError> {
  Ok(Json(app.services.files.log_files().await?))
}

/// One log file's text, ranges honored. The name is a bare file name ending in `.log`.
#[utoipa::path(
  get, path = "/logs/files/{filename}", tag = "logs",
  params(("filename" = String, Path, description = "the log file's name")),
  responses(
    (status = 200, content_type = "text/plain", body = String),
    (status = 206, content_type = "text/plain", body = String),
    (status = 400, body = api_types::ErrorBody), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 416, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn get_log_file(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  Path(filename): Path<String>,
  method: Method,
  headers: HeaderMap,
) -> Result<Response<Streamed>, ApiError> {
  log_file_name(&filename)?;
  let request = content_request(
    &method,
    headers,
    Some(admin.principal),
    ContentQuery::default(),
  );
  Ok(app.services.files.log_file(&filename, request).await?)
}

/// Refuses a log file name that is blank, holds a separator or a character no file name may
/// hold, or does not end in `.log`.
fn log_file_name(name: &str) -> Result<(), ServiceError> {
  if name.trim().is_empty() {
    return Err(ServiceError::bad_request("Filename is required"));
  }
  if name.contains(['/', '\\']) {
    return Err(ServiceError::bad_request(
      "Filename must not contain a path",
    ));
  }
  let invalid = reseek_config::safety::Os::CURRENT.invalid_filename_chars();
  if name.chars().any(|c| invalid.contains(&c)) {
    return Err(ServiceError::bad_request(
      "Filename contains one or more invalid characters",
    ));
  }
  if !name.to_ascii_lowercase().ends_with(".log") {
    return Err(ServiceError::forbidden("Only .log files may be retrieved"));
  }
  Ok(())
}

/// Answers a request to collect garbage, which a program without a collector has nothing to do
/// for.
async fn collect_garbage(_admin: Authorized<Administrator>) -> StatusCode {
  StatusCode::OK
}

/// Refuses a memory dump; the daemon does not write them.
async fn dump(_admin: Authorized<Administrator>) -> ApiError {
  warn!("memory dump asked for; dumps are not written");
  ServiceError::forbidden("Memory dumps are not available")
    .logged()
    .into()
}

/// The Soulseek client's own records of its transfers.
async fn debug_transfers(
  State(app): State<AppState>,
  _admin: Authorized<Administrator>,
) -> Result<Json<DebugTransfers>, ApiError> {
  Ok(Json(app.services.transfers.client_transfers().await?))
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::testing::{OUTSIDE, app, request, with};

  /// Loopback is a trusted network, so it is an administrator at the UI; the key is not.
  const ADMIN: &str = "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
                       [web.authentication.api_keys.robot]\nkey = \"robot-key-0123456789\"\n\
                       role = \"administrator\"\n";

  #[tokio::test]
  async fn a_restart_starts_the_daemon_again_and_a_key_may_not_stop_or_restart_it() {
    let app = app(ADMIN, &[]).await;
    for action in ["restart", "shutdown"] {
      let by_key = with(
        request("POST", &format!("/api/v0/application/{action}"), None),
        "x-api-key",
        "robot-key-0123456789",
      );
      assert_eq!(app.send_from(OUTSIDE, by_key).await.status, 403, "{action}");
    }
    assert!(!app.state.shutdown.is_cancelled());
    let answer = app
      .send(request("POST", "/api/v0/application/restart", None))
      .await;
    assert_eq!(answer.status, 204);
    assert!(app.state.restart_requested());
    assert!(app.state.shutdown.is_cancelled());
  }

  #[tokio::test]
  async fn the_data_tab_lists_the_database_files_and_vacuums_one() {
    let app = app(ADMIN, &[]).await;
    let listed = app
      .send(request("GET", "/api/v0/application/data", None))
      .await;
    assert_eq!(listed.status, 200);
    let files = listed.json();
    let names: Vec<_> = files
      .as_array()
      .unwrap()
      .iter()
      .map(|f| f["name"].as_str().unwrap().to_string())
      .collect();
    for name in ["auth", "events", "transfers"] {
      assert!(names.contains(&name.to_string()), "{names:?}");
    }
    let auth = files
      .as_array()
      .unwrap()
      .iter()
      .find(|f| f["name"] == "auth")
      .unwrap();
    assert!(auth["sizeBytes"].as_u64().unwrap() > 0);
    assert!(auth["path"].as_str().unwrap().ends_with("auth.db"));
    let vacuum = |name: &str| {
      request(
        "POST",
        &format!("/api/v0/application/data/{name}/vacuum"),
        None,
      )
    };
    assert_eq!(app.send(vacuum("transfers")).await.status, 204);
    assert_eq!(app.send(vacuum("nothing")).await.status, 404);
    let by_key = with(vacuum("events"), "x-api-key", "robot-key-0123456789");
    assert_eq!(app.send_from(OUTSIDE, by_key).await.status, 204);
  }

  #[test]
  fn log_file_names_are_bare_log_files() {
    assert!(log_file_name("reseek-20261025.log").is_ok());
    assert!(log_file_name("Upper.LOG").is_ok());
    for (name, status) in [
      ("", 400),
      ("  ", 400),
      ("../reseek.log", 400),
      ("dir\\x.log", 400),
      ("a\0.log", 400),
      ("reseek.txt", 403),
    ] {
      assert_eq!(
        log_file_name(name).unwrap_err().status(),
        status,
        "{name:?}"
      );
    }
  }
}
