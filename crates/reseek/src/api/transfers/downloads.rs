//! The downloads routes: listing, enqueueing as a download job, the place in a peer's queue,
//! the order of the local queue, canceling and removing.

use std::collections::HashSet;

use api_types::Page;
use api_types::transfers::{
  BulkRequest, BulkResult, CancelQuery, DownloadQueue, EnqueueDownloadGroup,
  EnqueueDownloadJobRequest, EnqueueDownloadJobResponse, IncludeRemovedQuery, MoveQueuedDownloads,
  Transfer, TransferListQuery, TransferQuery, UserResponse,
};
use api_types::users::UsernameQuery;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::list_query;
use crate::api::error::ApiError;
use crate::api::extract::{Id, Json, NamedUser, Query};
use crate::api::validate::USERNAME_CHARS;
use crate::app::AppState;
use crate::auth::{AnyRole, Authorized, ReadWrite};
use crate::error::ServiceError;
use crate::safety::{non_traversing, relative_everywhere};
use crate::transfers::downloads::from_folder;

/// The downloads routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list))
    .routes(routes!(page))
    .routes(routes!(user_downloads))
    .routes(routes!(download, cancel))
    .routes(routes!(place_in_queue))
    .routes(routes!(enqueue_job))
    .routes(routes!(remove_completed))
    .routes(routes!(bulk))
    .routes(routes!(queue_order, move_queued))
}

/// The downloads waiting in the local queue, in the order they start.
#[utoipa::path(
  get, path = "/transfers/downloads/queue", tag = "transfers",
  responses((status = 200, body = DownloadQueue), (status = 401, body = api_types::ErrorBody))
)]
async fn queue_order(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Json<DownloadQueue> {
  Json(DownloadQueue {
    ids: app.downloads.queue_order(),
  })
}

/// Moves waiting downloads in the local queue, in the order given, to just before another
/// waiting download or to the end; downloads not waiting are left where they are. Answers with
/// the new order, which a `transfers.queue` frame also carries.
#[utoipa::path(
  post, path = "/transfers/downloads/queue", tag = "transfers",
  request_body = MoveQueuedDownloads,
  responses(
    (status = 200, body = DownloadQueue), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody)
  )
)]
async fn move_queued(
  State(app): State<AppState>,
  _caller: Authorized<ReadWrite>,
  Json(body): Json<MoveQueuedDownloads>,
) -> Json<DownloadQueue> {
  app.downloads.move_queued(&body.ids, body.before).await;
  Json(DownloadQueue {
    ids: app.downloads.queue_order(),
  })
}

/// Every download, grouped by user and remote directory.
#[utoipa::path(
  operation_id = "list_downloads",
  get, path = "/transfers/downloads", tag = "transfers", params(IncludeRemovedQuery),
  responses(
    (status = 200, body = Vec<UserResponse>), (status = 401, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn list(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(query): Query<IncludeRemovedQuery>,
) -> Result<Json<Vec<UserResponse>>, ApiError> {
  app
    .services
    .transfers
    .downloads(query.include_removed)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// A page of downloads, flat, filtered and sorted.
#[utoipa::path(
  operation_id = "page_downloads",
  get, path = "/transfers/downloads/list", tag = "transfers", params(TransferListQuery),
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
  Ok(Json(app.services.transfers.download_list(query).await?))
}

/// The downloads from one user, grouped by remote directory.
#[utoipa::path(
  get, path = "/transfers/downloads/{username}", tag = "transfers",
  params(("username" = String, Path, description = "the peer"), UsernameQuery),
  responses(
    (status = 200, body = UserResponse), (status = 401, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn user_downloads(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
) -> Result<Json<UserResponse>, ApiError> {
  app
    .services
    .transfers
    .user_downloads(&username)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// One download; `includeHistory` adds the states it went through.
#[utoipa::path(
  get, path = "/transfers/downloads/{username}/{id}", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the download's id"),
    TransferQuery
  ),
  responses(
    (status = 200, body = Transfer), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn download(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
  Query(query): Query<TransferQuery>,
) -> Result<Json<Transfer>, ApiError> {
  app
    .services
    .transfers
    .download(&username, id, query.include_history)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// Asks the peer for a queued download's place in its queue: null when the peer answers -1, as
/// some clients do for a place they don't know.
#[utoipa::path(
  get, path = "/transfers/downloads/{username}/{id}/position", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the download's id")
  ),
  responses(
    (status = 200, body = Option<u32>, content_type = "application/json"),
    (status = 400, body = api_types::ErrorBody), (status = 401, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 409, body = api_types::ErrorBody), (status = 502, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody), (status = 504, body = api_types::ErrorBody)
  )
)]
async fn place_in_queue(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  NamedUser(username): NamedUser,
  Id(id): Id<Uuid>,
) -> Result<Json<Option<u32>>, ApiError> {
  app
    .services
    .transfers
    .place_in_queue(&username, id)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// Enqueues files as one download job, in groups of files from one user each, told of once when
/// every download of it has ended. The job is refused whole when a group is not valid; a group
/// refused when it is enqueued, such as one whose user is offline, carries why and leaves the
/// others enqueued. Answered 201 when every file was enqueued, 207 when some were, and 200 when
/// none was.
#[utoipa::path(
  post, path = "/transfers/downloads/jobs", tag = "transfers",
  request_body = EnqueueDownloadJobRequest,
  responses(
    (status = 201, body = EnqueueDownloadJobResponse),
    (status = 207, body = EnqueueDownloadJobResponse),
    (status = 200, body = EnqueueDownloadJobResponse),
    (status = 400, body = api_types::ErrorBody), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 429, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn enqueue_job(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Json(request): Json<EnqueueDownloadJobRequest>,
) -> Result<Response, ApiError> {
  if request.groups.is_empty() {
    return Err(
      ServiceError::bad_request("The field Groups must contain at least one group").into(),
    );
  }
  for group in &request.groups {
    group_request(group)?;
  }
  let asked: usize = request.groups.iter().map(|g| g.files.len()).sum();
  let answer = app.services.transfers.enqueue_job(request).await?;
  let enqueued: usize = answer.groups.iter().map(|g| g.enqueued.len()).sum();
  info!(
    by = caller.principal.subject,
    job = %answer.id,
    groups = answer.groups.len(),
    refused = answer.groups.iter().filter(|g| g.error.is_some()).count(),
    asked,
    enqueued,
    "download job enqueued"
  );
  let status = if enqueued == asked {
    StatusCode::CREATED
  } else if enqueued > 0 {
    StatusCode::MULTI_STATUS
  } else {
    StatusCode::OK
  };
  Ok((status, Json(answer)).into_response())
}

/// Refuses a group whose search id is nil, whose username is blank or too long, whose files are
/// none, repeated, unnamed, too large or step outside their directory, or whose destination is
/// not a relative path that stays inside the downloads directory.
fn group_request(request: &EnqueueDownloadGroup) -> Result<(), ApiError> {
  if request.search_id == Some(Uuid::nil()) {
    return Err(
      ServiceError::bad_request("The SearchId field must not contain an empty GUID/UUID").into(),
    );
  }
  if request.username.trim().is_empty() {
    return Err(ServiceError::bad_request("The Username field is required").into());
  }
  if request.username.chars().count() > USERNAME_CHARS {
    return Err(
      ServiceError::bad_request("The Username field must be between 1 and 500 characters").into(),
    );
  }
  if request.files.is_empty() {
    return Err(ServiceError::bad_request("The field Files must contain at least one file").into());
  }
  let mut seen = HashSet::new();
  for file in &request.files {
    if file.filename.trim().is_empty() {
      return Err(ServiceError::bad_request("The Filename field is required").into());
    }
    non_traversing("Filename", &file.filename).map_err(ServiceError::bad_request)?;
    if file.size > i64::MAX as u64 {
      return Err(
        ServiceError::bad_request(format!("The field Size must be between 0 and {}", i64::MAX))
          .into(),
      );
    }
    if !seen.insert(file.filename.as_str()) {
      return Err(
        ServiceError::bad_request("Two or more files in the request are repeated").into(),
      );
    }
  }
  if let Some(destination) = &request.destination {
    if destination.is_empty() {
      return Err(
        ServiceError::bad_request("The Destination field must contain at least one character")
          .into(),
      );
    }
    if destination.trim().is_empty() {
      return Err(
        ServiceError::bad_request("The Destination field must not contain only whitespace").into(),
      );
    }
    relative_everywhere("Destination", destination).map_err(ServiceError::bad_request)?;
    non_traversing("Destination", destination).map_err(ServiceError::bad_request)?;
  }
  if let Some(folder) = &request.folder {
    // a written destination replaces the pattern the folder's tree goes into
    if request.destination.is_some() {
      return Err(
        ServiceError::bad_request("The fields Destination and Folder must not both be given")
          .into(),
      );
    }
    if let Some(outside) = request
      .files
      .iter()
      .find(|file| from_folder(folder, &file.filename).is_none())
    {
      return Err(
        ServiceError::bad_request(format!(
          "The file {} is not under the Folder {folder}",
          outside.filename
        ))
        .into(),
      );
    }
  }
  Ok(())
}

/// Cancels a download; `remove` also removes it from the listings once it has completed.
#[utoipa::path(
  operation_id = "cancel_download",
  delete, path = "/transfers/downloads/{username}/{id}", tag = "transfers",
  params(
    ("username" = String, Path, description = "the peer"), UsernameQuery,
    ("id" = Uuid, Path, description = "the download's id"),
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
    .cancel_download(&username, id, query.remove)
    .await?;
  info!(by = caller.principal.subject, username, %id, remove = query.remove, "download canceled");
  Ok(StatusCode::NO_CONTENT)
}

/// Removes every completed download from the listings; the reports still count them.
#[utoipa::path(
  operation_id = "remove_completed_downloads",
  delete, path = "/transfers/downloads/all/completed", tag = "transfers",
  responses(
    (status = 204, description = "removed"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn remove_completed(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
) -> Result<StatusCode, ApiError> {
  app.services.transfers.remove_completed_downloads().await?;
  info!(by = caller.principal.subject, "completed downloads removed");
  Ok(StatusCode::NO_CONTENT)
}

/// Cancels, removes or retries several downloads in one call.
#[utoipa::path(
  operation_id = "bulk_downloads",
  post, path = "/transfers/downloads/bulk", tag = "transfers", request_body = BulkRequest,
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
  let result = app.services.transfers.bulk_downloads(request).await?;
  info!(
    by = caller.principal.subject,
    ?action,
    ok = result.ok.len(),
    failed = result.failed.len(),
    "bulk download action"
  );
  Ok(Json(result))
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::transfers::EnqueueDownloadFile;

  fn file(filename: &str, size: u64) -> EnqueueDownloadFile {
    EnqueueDownloadFile {
      filename: filename.to_string(),
      size,
    }
  }

  fn group_of(files: Vec<EnqueueDownloadFile>, destination: Option<&str>) -> EnqueueDownloadGroup {
    EnqueueDownloadGroup {
      username: "alice".to_string(),
      files,
      destination: destination.map(str::to_string),
      folder: None,
      search_id: None,
    }
  }

  fn refusal(request: &EnqueueDownloadGroup) -> String {
    format!("{:?}", group_request(request).unwrap_err())
  }

  #[test]
  fn groups_refuse_what_cannot_be_downloaded_safely() {
    let fine = group_of(vec![file("@@a\\Music\\01.flac", 1)], Some("Artist/Album"));
    assert!(group_request(&fine).is_ok());
    let mut nil_search = fine.clone();
    nil_search.search_id = Some(Uuid::nil());
    assert!(refusal(&nil_search).contains("SearchId field"));
    let mut blank = fine.clone();
    blank.username = "  ".to_string();
    assert!(refusal(&blank).contains("Username field is required"));
    let mut long = fine.clone();
    long.username = "x".repeat(501);
    assert!(refusal(&long).contains("between 1 and 500"));
    assert!(refusal(&group_of(vec![], None)).contains("at least one file"));
    let repeated = group_of(vec![file("a\\b", 1), file("a\\b", 2)], None);
    assert!(refusal(&repeated).contains("repeated"));
    let traversing = group_of(vec![file("a\\..\\b", 1)], None);
    assert!(refusal(&traversing).contains("field Filename contains one or more unsafe"));
    let huge = group_of(vec![file("a", u64::MAX)], None);
    assert!(refusal(&huge).contains("Size must be between 0 and 9223372036854775807"));
    for (destination, message) in [
      ("", "at least one character"),
      ("   ", "only whitespace"),
      ("/srv/music", "relative path on all operating systems"),
      ("C:\\Music", "relative path on all operating systems"),
      (
        "Artist/../..",
        "field Destination contains one or more unsafe",
      ),
    ] {
      let request = group_of(vec![file("a", 1)], Some(destination));
      assert!(refusal(&request).contains(message), "{destination:?}");
    }
    let album = |files: Vec<EnqueueDownloadFile>| EnqueueDownloadGroup {
      folder: Some("@@a\\Album".to_string()),
      ..group_of(files, None)
    };
    assert!(group_request(&album(vec![file("@@a\\Album\\CD1\\01.flac", 1)])).is_ok());
    let outside = album(vec![
      file("@@a\\Album\\01.flac", 1),
      file("@@a\\Albums\\01.flac", 1),
    ]);
    assert!(refusal(&outside).contains("@@a\\\\Albums\\\\01.flac is not under the Folder"));
    let both = EnqueueDownloadGroup {
      destination: Some("Kept".to_string()),
      ..album(vec![file("@@a\\Album\\01.flac", 1)])
    };
    assert!(refusal(&both).contains("must not both be given"));
  }
}
