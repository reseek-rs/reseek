//! The searches routes: starting a search, listing searches, reading one with its responses,
//! stopping and deleting it, and the wishlist. Reading takes the ReadOnly role, the rest
//! ReadWrite.

use std::time::Duration;

use api_types::search::{
  AddWishlistItem, FILE_LIMIT_MAX, RESPONSE_LIMIT_MAX, Search, SearchGetQuery, SearchListQuery,
  SearchRequest, SearchResponse, SearchScopeType, WishlistItem,
};
use axum::extract::State;
use axum::http::StatusCode;
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use super::error::ApiError;
use super::extract::{Json, Path, Query};
use super::validate;
use crate::app::AppState;
use crate::http::auth::{AnyRole, Authorized, ReadWrite};
use reseek_core::error::ServiceError;
use reseek_searches::Canceled;

/// The shortest wait for another response.
const SHORTEST_TIMEOUT: Duration = Duration::from_secs(1);

/// The searches routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list, start))
    .routes(routes!(get, delete))
    .routes(routes!(cancel))
    .routes(routes!(responses))
    .routes(routes!(wishlist, add_wish))
    .routes(routes!(remove_wish))
}

/// The wishlist: saved searches run again one at a time on the server's wishlist interval,
/// each telling of the files it finds that it had not found before.
#[utoipa::path(
  get, path = "/searches/wishlist", tag = "searches",
  responses((status = 200, body = Vec<WishlistItem>), (status = 401, body = api_types::ErrorBody))
)]
async fn wishlist(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Result<Json<Vec<WishlistItem>>, ApiError> {
  Ok(Json(app.searches.wishlist().await?))
}

/// Adds a search to the wishlist; one with the same text, ignoring case, is answered as it is.
#[utoipa::path(
  post, path = "/searches/wishlist", tag = "searches", request_body = AddWishlistItem,
  responses(
    (status = 200, body = WishlistItem), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody)
  )
)]
async fn add_wish(
  State(app): State<AppState>,
  _caller: Authorized<ReadWrite>,
  Json(body): Json<AddWishlistItem>,
) -> Result<Json<WishlistItem>, ApiError> {
  Ok(Json(app.searches.add_wish(&body.search_text).await?))
}

/// Takes a search off the wishlist.
#[utoipa::path(
  delete, path = "/searches/wishlist/{id}", tag = "searches",
  params(("id" = Uuid, Path, description = "the wishlist item's id")),
  responses(
    (status = 204, description = "removed"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody)
  )
)]
async fn remove_wish(
  State(app): State<AppState>,
  _caller: Authorized<ReadWrite>,
  Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
  app.searches.remove_wish(id).await?;
  Ok(StatusCode::NO_CONTENT)
}

/// Starts a search and answers with its record before any response arrives; the responses
/// follow on the event stream.
#[utoipa::path(
  post, path = "/searches", tag = "searches", request_body = SearchRequest,
  responses(
    (status = 200, body = Search), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 409, body = api_types::ErrorBody), (status = 429, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn start(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Json(request): Json<SearchRequest>,
) -> Result<Json<Search>, ApiError> {
  let search_timeout = timeout(&request.search_timeout)?;
  search_request(&request)?;
  let search = app.services.searches.start(request, search_timeout).await?;
  info!(
    by = caller.principal.subject,
    id = %search.id,
    text = search.search_text,
    "search started"
  );
  Ok(Json(search))
}

/// How long the search waits for another response, at least a second.
fn timeout(text: &str) -> Result<Duration, ServiceError> {
  let duration = validate::duration("searchTimeout", text)?;
  if duration < SHORTEST_TIMEOUT {
    return Err(ServiceError::bad_request(
      "The value of searchTimeout must be at least 1s",
    ));
  }
  Ok(duration)
}

/// Refuses a search with text [`reseek_searches::searchable`] refuses, with a response or file
/// limit out of range, or with a scope that names the wrong number of users or rooms.
/// `Searches::reached` works out whom a rooms or buddies scope reaches.
fn search_request(request: &SearchRequest) -> Result<(), ServiceError> {
  reseek_searches::searchable(&request.search_text)?;
  validate::limit("responseLimit", request.response_limit, RESPONSE_LIMIT_MAX)?;
  validate::limit("fileLimit", request.file_limit, FILE_LIMIT_MAX)?;
  let subjects = request.scope.subjects.len();
  match request.scope.scope_type {
    SearchScopeType::User if subjects == 0 => Err(ServiceError::bad_request(
      "A user search must name at least one user",
    )),
    SearchScopeType::Room if subjects != 1 => Err(ServiceError::bad_request(
      "A room search must name one room",
    )),
    _ => Ok(()),
  }
}

/// The searches, without their responses, oldest first unless `order` says otherwise.
#[utoipa::path(
  operation_id = "list_searches",
  get, path = "/searches", tag = "searches", params(SearchListQuery),
  responses(
    (status = 200, body = Vec<Search>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn list(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Query(query): Query<SearchListQuery>,
) -> Result<Json<Vec<Search>>, ApiError> {
  Ok(Json(app.services.searches.list(query).await?))
}

/// One search; `includeResponses` adds its responses.
#[utoipa::path(
  get, path = "/searches/{id}", tag = "searches",
  params(("id" = Uuid, Path, description = "the search's id"), SearchGetQuery),
  responses(
    (status = 200, body = Search), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn get(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Path(id): Path<Uuid>,
  Query(query): Query<SearchGetQuery>,
) -> Result<Json<Search>, ApiError> {
  app
    .services
    .searches
    .get(id, query.include_responses)
    .await
    .map(Json)
    .map_err(ApiError::from)
}

/// One search's responses: those taken so far while it runs.
#[utoipa::path(
  get, path = "/searches/{id}/responses", tag = "searches",
  params(("id" = Uuid, Path, description = "the search's id")),
  responses(
    (status = 200, body = Vec<SearchResponse>), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn responses(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Path(id): Path<Uuid>,
) -> Result<Json<Vec<SearchResponse>>, ApiError> {
  Ok(Json(app.services.searches.responses(id).await?))
}

/// Stops a running search. 409 for a search that has ended.
#[utoipa::path(
  operation_id = "cancel_search",
  post, path = "/searches/{id}/cancel", tag = "searches",
  params(("id" = Uuid, Path, description = "the search's id")),
  responses(
    (status = 204, description = "stopping"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 409, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn cancel(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
  match app.services.searches.cancel(id).await? {
    Canceled::Now => {
      info!(by = caller.principal.subject, %id, "search canceled");
      Ok(StatusCode::NO_CONTENT)
    }
    Canceled::Already => Err(ServiceError::conflict("The search has ended", None).into()),
  }
}

/// Deletes a search, stopping it first when it runs.
#[utoipa::path(
  operation_id = "delete_search",
  delete, path = "/searches/{id}", tag = "searches",
  params(("id" = Uuid, Path, description = "the search's id")),
  responses(
    (status = 204, description = "deleted"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn delete(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
  app.services.searches.delete(id).await?;
  info!(by = caller.principal.subject, %id, "search deleted");
  Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn timeouts_are_durations_of_a_second_or_more() {
    let seconds = Duration::from_secs;
    assert_eq!(timeout("15s").unwrap(), seconds(15));
    assert_eq!(timeout("1m 30s").unwrap(), seconds(90));
    assert!(timeout("500ms").is_err());
    assert!(timeout("soon").is_err());
    let read: SearchRequest = serde_json::from_str(r#"{"searchText":"x"}"#).unwrap();
    assert_eq!(timeout(&read.search_timeout).unwrap(), seconds(15));
    assert!(
      serde_json::from_str::<SearchRequest>(r#"{"searchText":"x","searchTimeout":15000}"#).is_err(),
      "a bare number names no unit"
    );
  }

  #[test]
  fn a_room_search_names_one_room() {
    let request = |text: &str| -> SearchRequest {
      serde_json::from_value(serde_json::json!({ "searchText": text })).unwrap()
    };
    assert!(
      search_request(&request("-live")).is_err(),
      "the text is checked"
    );
    let mut room = request("animals");
    room.scope.scope_type = SearchScopeType::Room;
    assert!(search_request(&room).is_err());
    room.scope.subjects = vec!["indie".into()];
    assert!(search_request(&room).is_ok());
  }

  #[test]
  fn response_and_file_limits_run_from_one_to_their_maximum() {
    for (name, max) in [
      ("responseLimit", RESPONSE_LIMIT_MAX),
      ("fileLimit", FILE_LIMIT_MAX),
    ] {
      let request = |limit: u32| -> SearchRequest {
        serde_json::from_value(serde_json::json!({ "searchText": "animals", name: limit })).unwrap()
      };
      for refused in [0, max + 1] {
        let error = search_request(&request(refused)).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST, "{name} {refused}");
      }
      for accepted in [1, max] {
        assert!(
          search_request(&request(accepted)).is_ok(),
          "{name} {accepted}"
        );
      }
    }
  }
}
