//! What a group's members, and blocked users, are told of our account: reading what a group sets,
//! and its picture, uploaded as our own profile's is. The other settings are options, changed as
//! the group's upload settings are.

use std::collections::BTreeMap;
use std::path::Path as FilePath;

use api_types::users::{Figure, FreeSlot, GroupAnswers, GroupPicture, RealFigure};
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use cascade::Loaded;
use reseek_config::{self as config, BLACKLISTED_GROUP, Options, enums};
use reseek_core::error::ServiceError;
use reseek_peers::profile::{is_stored_group_picture, read_picture, stored_group_path};
use reseek_users::{picture_response, picture_tag};
use serde_json::Value;
use tracing::{info, warn};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::error::ApiError;
use crate::api::extract::{Json, Path};
use crate::api::options::remote;
use crate::api::profile::{Failed, discard, stage, target, uploaded, write};
use crate::app::AppState;
use crate::http::auth::{Administrator, AnyRole, Authorized};

/// The option that holds the user-defined groups, which is written whole.
const USER_DEFINED: &str = "transfers.groups.user_defined";

/// The routes of what groups are told.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(get_answers))
    .routes(routes!(
      get_group_picture,
      put_group_picture,
      delete_group_picture
    ))
}

/// Where `picture`, the one the group `name` sets, is fetched. A group's name needs no escaping.
pub fn picture_url(name: &str, picture: &[u8]) -> String {
  format!("/api/v0/groups/{name}/picture?v={}", picture_tag(picture))
}

/// What the members of `leechers`, `buddies` or a user-defined group are told about our account in
/// place of what everyone is told, or for `blacklisted` every user blocked from uploads.
#[utoipa::path(
  operation_id = "group_answers",
  get, path = "/groups/{name}/answers", tag = "users",
  params(("name" = String, Path, description = "the group")),
  responses(
    (status = 200, body = GroupAnswers), (status = 401, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody)
  )
)]
async fn get_answers(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Path(name): Path<String>,
) -> Result<Json<GroupAnswers>, ApiError> {
  let current = app.config.current();
  let set = answers(&current.values, &name)?;
  let picture = match &set.picture {
    None => None,
    Some(config::GroupPicture::None) => Some(GroupPicture::None),
    Some(config::GroupPicture::File(path)) => Some(GroupPicture::File {
      url: read_picture(path)
        .await
        .map(|picture| picture_url(&name, &picture)),
    }),
  };
  Ok(Json(GroupAnswers {
    description: set.description.clone(),
    picture,
    upload_slots: set.upload_slots.map(figure),
    queue_length: set.queue_length.map(figure),
    free_slot: set.free_slot.map(|slot| match slot {
      enums::FreeSlot::Real => FreeSlot::Real,
      enums::FreeSlot::Yes => FreeSlot::Yes,
      enums::FreeSlot::No => FreeSlot::No,
    }),
    upload_speed: set.upload_speed.map(figure),
    queue_place: set.queue_place.map(figure),
    refusal_reason: set.refusal_reason.clone(),
  }))
}

/// The picture a group's members are sent with our profile.
#[utoipa::path(
  get, path = "/groups/{name}/picture", tag = "users",
  params(
    ("name" = String, Path, description = "the group"), api_types::profile::PictureVersion
  ),
  responses(
    (status = 200, content_type = "image/*", body = api_types::files::FileContent),
    (status = 401, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody)
  )
)]
async fn get_group_picture(
  State(app): State<AppState>,
  _caller: Authorized<AnyRole>,
  Path(name): Path<String>,
) -> Result<Response, ApiError> {
  let current = app.config.current();
  let picture = match &answers(&current.values, &name)?.picture {
    Some(config::GroupPicture::File(path)) => read_picture(path).await,
    Some(config::GroupPicture::None) | None => None,
  }
  .ok_or_else(|| ServiceError::not_found(format!("No picture is set for the group {name}")))?;
  // its URL changes with it, so a copy kept a day is never stale
  Ok(picture_response(picture, "private, max-age=86400").map(Body::new))
}

/// Sets the picture a group's members are sent: a JPEG, PNG, GIF, WebP or BMP image of at most
/// 1 MiB, kept as a JPEG at most 512 pixels on its longest side.
#[utoipa::path(
  put, path = "/groups/{name}/picture", tag = "users",
  params(("name" = String, Path, description = "the group")),
  request_body(
    description = "the image",
    content(
      (api_types::files::FileContent = "image/jpeg"), (api_types::files::FileContent = "image/png"),
      (api_types::files::FileContent = "image/gif"), (api_types::files::FileContent = "image/webp"),
      (api_types::files::FileContent = "image/bmp")
    )
  ),
  responses(
    (status = 204, description = "changed"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody), (status = 409, body = api_types::ErrorBody),
    (status = 413, body = api_types::ErrorBody), (status = 415, body = api_types::ErrorBody)
  )
)]
async fn put_group_picture(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  Path(name): Path<String>,
  headers: HeaderMap,
  body: Body,
) -> Result<StatusCode, ApiError> {
  let current = app.config.current();
  remote(
    &current,
    "Blocked group picture change; remote configuration is disabled",
  )?;
  // a change that cannot be made is refused before the upload is read
  let edit = Edit::new(&current, &name, None)?;
  target(&current, &admin.principal, &edit.key, false)?;
  let jpeg = uploaded(&headers, body).await?;
  let _writing = app.profile_writes.lock().await;
  let path = stored_group_path(&app.paths.data, &jpeg);
  let failed =
    |e: std::io::Error| ServiceError::internal(format!("keeping {}: {e}", path.display()));
  // the option is checked against a readable file, so the picture is kept first; its name is its
  // own, so whatever is told until the option is written stays as it is
  let kept_before = tokio::fs::try_exists(&path).await.map_err(failed)?;
  if !kept_before {
    let staged = stage(&path, &jpeg).await.map_err(failed)?;
    tokio::fs::rename(&staged, &path).await.map_err(failed)?;
  }
  if let Err(failed) = change(&app, &admin, &name, Some(&path)).await {
    if !kept_before && matches!(failed, Failed::Unwritten(_)) {
      discard(&path).await;
    }
    return Err(ServiceError::from(failed).into());
  }
  info!(
    by = admin.principal.subject,
    group = name,
    bytes = jpeg.len(),
    "group picture changed"
  );
  Ok(StatusCode::NO_CONTENT)
}

/// Takes out what a group sets for the picture, so its members are sent the one of their next group
/// or of our profile, and removes the picture uploaded for it.
#[utoipa::path(
  delete, path = "/groups/{name}/picture", tag = "users",
  params(("name" = String, Path, description = "the group")),
  responses(
    (status = 204, description = "removed"), (status = 401, body = api_types::ErrorBody),
    (status = 403, body = api_types::ErrorBody), (status = 404, body = api_types::ErrorBody),
    (status = 409, body = api_types::ErrorBody)
  )
)]
async fn delete_group_picture(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
  remote(
    &app.config.current(),
    "Blocked group picture removal; remote configuration is disabled",
  )?;
  let _writing = app.profile_writes.lock().await;
  change(&app, &admin, &name, None)
    .await
    .map_err(ServiceError::from)?;
  info!(
    by = admin.principal.subject,
    group = name,
    "group picture removed"
  );
  Ok(StatusCode::NO_CONTENT)
}

fn figure(figure: config::Figure) -> Figure {
  match figure {
    config::Figure::Real => Figure::Real(RealFigure::Real),
    config::Figure::Fixed(number) => Figure::Fixed(number),
  }
}

/// What the group `name` of `options` sets, or blocked users are told for `blacklisted`.
fn answers<'a>(options: &'a Options, name: &str) -> Result<&'a config::GroupAnswers, ServiceError> {
  let groups = &options.transfers.groups;
  match name {
    BLACKLISTED_GROUP => Some(&groups.blacklisted.answers),
    name => groups.answers(name),
  }
  .ok_or_else(|| ServiceError::not_found(format!("No answers can be set for a group {name}")))
}

/// A change of the picture a group sets, as the options are written.
struct Edit {
  /// the option written
  key: String,
  set: BTreeMap<String, Value>,
  unset: Vec<String>,
  /// the revision of the options the change is made from, for an option that holds more than the
  /// picture
  read: Option<String>,
}

impl Edit {
  /// The picture of the group `name` set to the file at `picture`, or taken out.
  fn new(
    current: &Loaded<Options>,
    name: &str,
    picture: Option<&FilePath>,
  ) -> Result<Self, ServiceError> {
    answers(&current.values, name)?;
    let picture = picture.map(|path| Value::String(path.display().to_string()));
    if !current
      .values
      .transfers
      .groups
      .user_defined
      .contains_key(name)
    {
      let key = format!("transfers.groups.{name}.answers.picture");
      let (set, unset) = match picture {
        Some(path) => (BTreeMap::from([(key.clone(), path)]), Vec::new()),
        None => (BTreeMap::new(), vec![key.clone()]),
      };
      return Ok(Self {
        key,
        set,
        unset,
        read: None,
      });
    }
    let mut groups = current.tree()["transfers"]["groups"]["user_defined"].clone();
    groups[name]["answers"]["picture"] = picture.unwrap_or(Value::Null);
    Ok(Self {
      key: USER_DEFINED.to_string(),
      set: BTreeMap::from([(USER_DEFINED.to_string(), groups)]),
      unset: Vec::new(),
      read: Some(current.revision.clone()),
    })
  }
}

/// Writes `picture` as the one the group `name` sets, or takes it out, then removes the uploaded
/// picture it had. For a caller holding the profile's writes.
async fn change(
  app: &AppState,
  admin: &Authorized<Administrator>,
  name: &str,
  picture: Option<&FilePath>,
) -> Result<(), Failed> {
  let by = &admin.principal;
  let current = app.config.current();
  let before = &answers(&current.values, name)
    .map_err(Failed::Unwritten)?
    .picture;
  let edit = Edit::new(&current, name, picture).map_err(Failed::Unwritten)?;
  let target =
    target(&current, by, &edit.key, !edit.unset.is_empty()).map_err(Failed::Unwritten)?;
  let Edit {
    set, unset, read, ..
  } = edit;
  write(app, by, target, set, unset, read.as_deref()).await?;
  if let Some(config::GroupPicture::File(path)) = before
    && is_stored_group_picture(&app.paths.data, path)
    && !is_named(&app.config.current(), path)
    && let Err(e) = tokio::fs::remove_file(path).await
  {
    warn!(path = %path.display(), error = %e, "replaced picture of a group not removed");
  }
  Ok(())
}

/// Whether an option names the file at `path`, in effect or under a runtime override, where it
/// counts again once the override ends.
fn is_named(current: &Loaded<Options>, path: &FilePath) -> bool {
  let below = current.overrides.values().map(|under| &under.declared);
  std::iter::once(current.tree())
    .chain(below)
    .any(|value| holds(value, path))
}

/// Whether `path` is one of the strings in `value`.
fn holds(value: &Value, path: &FilePath) -> bool {
  match value {
    Value::String(text) => FilePath::new(text) == path,
    Value::Array(items) => items.iter().any(|item| holds(item, path)),
    Value::Object(fields) => fields.values().any(|field| holds(field, path)),
    Value::Null | Value::Bool(_) | Value::Number(_) => false,
  }
}

#[cfg(test)]
mod tests;
