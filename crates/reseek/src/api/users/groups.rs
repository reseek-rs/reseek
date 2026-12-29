//! The groups: every group with how many users are in it, and moving or letting go everyone
//! put in one, such as a group the configuration no longer has. Which groups exist and their
//! settings are options; who is in them is changed per user with `PUT /users/{username}/groups`.

use api_types::users::{GroupList, GroupMembersChanged, GroupMove};
use axum::extract::State;
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::error::ApiError;
use crate::api::extract::{Json, Path};
use crate::app::AppState;
use crate::http::auth::{AnyRole, Authorized, ReadWrite};

/// The groups routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list))
    .routes(routes!(move_members))
    .routes(routes!(let_go))
}

/// Every group: those of the configuration in the order they go, `default` last, then the names of
/// groups it no longer has that still have members.
#[utoipa::path(
  operation_id = "list_groups",
  get, path = "/groups", tag = "users",
  responses(
    (status = 200, body = GroupList), (status = 401, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn list(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
) -> Result<Json<GroupList>, ApiError> {
  Ok(Json(app.services.users.groups().await?))
}

/// Moves every user put in a group into another group of the configuration, any but `default`. A
/// member of both is kept once, and one the group's rules put in it stays.
#[utoipa::path(
  post, path = "/groups/{name}/members/move", tag = "users", request_body = GroupMove,
  params(("name" = String, Path, description = "the group whose members move")),
  responses(
    (status = 200, body = GroupMembersChanged), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn move_members(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Path(name): Path<String>,
  Json(body): Json<GroupMove>,
) -> Result<Json<GroupMembersChanged>, ApiError> {
  let users = app.services.users.move_members(&name, &body.to).await?;
  info!(
    by = caller.principal.subject,
    from = name,
    to = body.to,
    users,
    "group moved"
  );
  Ok(Json(GroupMembersChanged { users }))
}

/// Takes every user put in a group out of it. One its rules put in it stays.
#[utoipa::path(
  delete, path = "/groups/{name}/members", tag = "users",
  params(("name" = String, Path, description = "the group")),
  responses(
    (status = 200, body = GroupMembersChanged), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 503, body = api_types::ErrorBody)
  )
)]
async fn let_go(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  Path(name): Path<String>,
) -> Result<Json<GroupMembersChanged>, ApiError> {
  let users = app.services.users.let_go_members(&name).await?;
  info!(
    by = caller.principal.subject,
    group = name,
    users,
    "group members let go"
  );
  Ok(Json(GroupMembersChanged { users }))
}
