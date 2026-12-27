//! The uploads routes: listing, why a queued upload waits, bumping it, canceling and removing,
//! and sending our files to a user who did not ask for them.

use api_types::Page;
use api_types::transfers::{
  BulkRequest, BulkResult, CancelQuery, SendFilesRequest, SendFilesResponse, Transfer,
  TransferListQuery, TransferQuery, UploadQueueStatus, UploadsQuery, UserResponse,
};
use api_types::users::UsernameQuery;
use axum::extract::State;
use axum::http::StatusCode;
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::list_query;
use crate::api::error::ApiError;
use crate::api::extract::{Id, Json, NamedUser, Query};
use crate::api::validate;
use crate::app::AppState;
use crate::http::auth::{Administrator, AnyRole, Authorized, ReadWrite};
use reseek_core::error::ServiceError;

/// The uploads routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list))
    .routes(routes!(page))
    .routes(routes!(user_uploads, send_files))
    .routes(routes!(upload, cancel))
    .routes(routes!(why))
    .routes(routes!(bump))
    .routes(routes!(remove_completed))
    .routes(routes!(bulk))
}

/// Every upload, grouped by user and remote directory; `since`, `until` and `limit` bound it.
#[utoipa::path(
  operation_id = "list_uploads",
  get, path = "/transfers/uploads", tag = "transfers", params(UploadsQuery),
  responses(
    (status = 200, body = Vec<UserResponse>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn list(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(query): Query<UploadsQuery>,
) -> Result<Json<Vec<UserResponse>>, ApiError> {
  if let Some(limit) = query.limit {
    validate::positive("limit", limit)?;
  }
  Ok(Json(app.services.transfers.uploads(query).await?))
}

/// A page of uploads, flat, filtered and sorted.
#[utoipa::path(
  operation_id = "page_uploads",
  get, path = "/transfers/uploads/list", tag = "transfers", params(TransferListQuery),
  responses(
    (status = 200, body = Page<Transfer>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn page(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(query): Query<TransferListQuery>,
) -> Result<Json<Page<Transfer>>, ApiError> {
  list_query(&query)?;
  Ok(Json(app.services.transfers.upload_list(query).await?))
}

/// The uploads to one user, grouped by remote directory; no directories when there are none.
#[utoipa::path(
  get, path = "/transfers/uploads/{username}", tag = "transfers",
  params(("username" = String, Path, description = "the peer"), UsernameQuery),
  responses(
    (status = 200, body = UserResponse), (status = 401, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn user_uploads(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
) -> Result<Json<UserResponse>, ApiError> {
  app
    .services
    .transfers
    .user_uploads(&username)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// Sends files we share to a user who did not ask for them: each is queued as an upload under
/// the usual queue and limits, as one the user asked for would be, and offered to them when its
/// turn comes; their client decides whether to take it. A file not shared with the user is
/// refused, and one queued or being sent to them already is answered apart and left as it is.
#[utoipa::path(
  post, path = "/transfers/uploads/{username}", tag = "transfers",
  params(("username" = String, Path, description = "the user to send the files to"), UsernameQuery),
  request_body = SendFilesRequest,
  responses(
    (status = 200, body = SendFilesResponse), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody)
  )
)]
async fn send_files(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  NamedUser(username): NamedUser,
  Json(body): Json<SendFilesRequest>,
) -> Result<Json<SendFilesResponse>, ApiError> {
  if username.trim().is_empty() {
    return Err(ServiceError::bad_request("Username is required").into());
  }
  if body.files.is_empty() {
    return Err(ServiceError::bad_request("At least one file is required").into());
  }
  let sent = app.uploads.send(&username, body.files).await;
  info!(
    by = caller.principal.subject,
    username,
    queued = sent.queued.len(),
    already_sending = sent.already_sending.len(),
    failed = sent.failed.len(),
    "files sent to a user"
  );
  Ok(Json(sent))
}

/// One upload; `includeHistory` adds the states it went through.
#[utoipa::path(
  get, path = "/transfers/uploads/{username}/{id}", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the upload's id"),
    TransferQuery
  ),
  responses(
    (status = 200, body = Transfer), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn upload(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
  Query(query): Query<TransferQuery>,
) -> Result<Json<Transfer>, ApiError> {
  app
    .services
    .transfers
    .upload(&username, id, query.include_history)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// Why a queued upload waits: its place, its group's slots, the global slots and the user's
/// limits.
#[utoipa::path(
  get, path = "/transfers/uploads/{username}/{id}/why", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the upload's id")
  ),
  responses(
    (status = 200, body = UploadQueueStatus), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn why(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
) -> Result<Json<UploadQueueStatus>, ApiError> {
  app
    .services
    .transfers
    .upload_queue_status(&username, id)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// Moves a queued upload to the front of its group's queue.
#[utoipa::path(
  post, path = "/transfers/uploads/{username}/{id}/bump", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the upload's id")
  ),
  responses(
    (status = 204, description = "bumped"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 409, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn bump(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
) -> Result<StatusCode, ApiError> {
  app.services.transfers.bump(&username, id).await?;
  info!(by = admin.principal.subject, username, %id, "upload bumped");
  Ok(StatusCode::NO_CONTENT)
}

/// Cancels an upload; `remove` also removes it from the listings once it has completed.
#[utoipa::path(
  operation_id = "cancel_upload",
  delete, path = "/transfers/uploads/{username}/{id}", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the upload's id"),
    CancelQuery
  ),
  responses(
    (status = 204, description = "canceled"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn cancel(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
  Query(query): Query<CancelQuery>,
) -> Result<StatusCode, ApiError> {
  app
    .services
    .transfers
    .cancel_upload(&username, id, query.remove)
    .await?;
  info!(by = caller.principal.subject, username, %id, remove = query.remove, "upload canceled");
  Ok(StatusCode::NO_CONTENT)
}

/// Removes every completed upload from the listings; the reports still count them.
#[utoipa::path(
  operation_id = "remove_completed_uploads",
  delete, path = "/transfers/uploads/all/completed", tag = "transfers",
  responses(
    (status = 204, description = "removed"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn remove_completed(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
) -> Result<StatusCode, ApiError> {
  app.services.transfers.remove_completed_uploads().await?;
  info!(by = caller.principal.subject, "completed uploads removed");
  Ok(StatusCode::NO_CONTENT)
}

/// Cancels or removes several uploads in one call; the other actions are refused per upload.
#[utoipa::path(
  operation_id = "bulk_uploads",
  post, path = "/transfers/uploads/bulk", tag = "transfers", request_body = BulkRequest,
  responses(
    (status = 200, body = BulkResult), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn bulk(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Json(request): Json<BulkRequest>,
) -> Result<Json<BulkResult>, ApiError> {
  let action = request.action;
  let result = app.services.transfers.bulk_uploads(request).await?;
  info!(
    by = caller.principal.subject,
    ?action,
    ok = result.ok.len(),
    failed = result.failed.len(),
    "bulk upload action"
  );
  Ok(Json(result))
}
