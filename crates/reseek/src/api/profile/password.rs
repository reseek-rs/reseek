//! Changing our Soulseek account's password: the server is asked first, and once it took the new
//! password the option is written where the settings page would write it, so the next login
//! uses it. Whatever would keep the option from being written refuses the change beforehand,
//! except an environment variable or flag that sets it: the change is made and logins use it
//! until the process ends, so the variable must follow before the next start.

use std::collections::BTreeMap;

use api_types::profile::PasswordChange;
use axum::extract::State;
use axum::http::StatusCode;
use cascade::Source;
use serde_json::Value;
use tracing::{error, info, warn};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{target, write};
use crate::api::error::ApiError;
use crate::api::extract::Json;
use crate::api::options::remote;
use crate::app::AppState;
use crate::http::auth::{Administrator, Authorized};
use reseek_core::error::ServiceError;

/// The option that holds the password.
const PASSWORD: &str = "soulseek.password";

/// The password route.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new().routes(routes!(change_password))
}

/// Changes the password of our Soulseek account. Takes being logged in. When the environment or
/// the command line sets the password it is not saved: logins use the new one until reseek
/// stops, and the next start logs in with the variable's or flag's unless it is changed too.
#[utoipa::path(
  put, path = "/application/password", tag = "application", request_body = PasswordChange,
  responses(
    (status = 204, description = "changed"), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 409, body = api_types::ErrorBody), (status = 502, body = api_types::ErrorBody),
    (status = 503, body = api_types::ErrorBody)
  )
)]
async fn change_password(
  State(app): State<AppState>,
  admin: Authorized<Administrator>,
  Json(change): Json<PasswordChange>,
) -> Result<StatusCode, ApiError> {
  remote(
    &app.config.current(),
    "Blocked password change; remote configuration is disabled",
  )?;
  if change.password.trim().is_empty() {
    return Err(ServiceError::bad_request("The password may not be blank").into());
  }
  let client = app.network.client();
  if !client.state().is_logged_in() {
    return Err(
      ServiceError::unavailable(Some("Not logged in to the Soulseek server".to_string())).into(),
    );
  }
  let _writing = app.profile_writes.lock().await;
  let current = app.config.current();
  // where the password is saved, or the variable or flag that keeps it from being saved
  let saving = match current.sources.get(PASSWORD).and_then(Source::fixed_by) {
    Some(by) => Err(by.to_string()),
    None => Ok(target(&current, &admin.principal, PASSWORD, false)?),
  };
  client
    .account()
    .change_password(&change.password)
    .await
    .map_err(|e| {
      ServiceError::upstream(
        "The server did not change the password",
        Some(e.to_string()),
      )
    })?;
  app.network.watchdog().password_changed(&change.password);
  let target = match saving {
    Ok(target) => target,
    Err(set_by) => {
      warn!(
        by = admin.principal.subject,
        set_by,
        "Soulseek account password changed but not saved; {set_by} still holds the old one, \
         which the next start logs in with"
      );
      return Ok(StatusCode::NO_CONTENT);
    }
  };
  let set = BTreeMap::from([(PASSWORD.to_string(), Value::String(change.password))]);
  // the server has the password already, so it is saved whatever changed meanwhile
  write(&app, &admin.principal, target, set, Vec::new(), None)
    .await
    .map_err(|e| {
      let e = ServiceError::from(e);
      // the account has the new password and the next login will try the old one
      error!(
        error = e.message(),
        "the server took the new password but it was not saved; set soulseek.password by hand"
      );
      ServiceError::conflict(
        "The server took the new password, but it was not saved",
        Some(e.message().to_string()),
      )
      .logged()
    })?;
  info!(
    by = admin.principal.subject,
    "Soulseek account password changed"
  );
  Ok(StatusCode::NO_CONTENT)
}
