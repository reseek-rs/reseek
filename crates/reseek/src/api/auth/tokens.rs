//! The API token routes: listing tokens with the configuration's API keys, creating a token
//! and renaming it or changing its expiry (only from a login session, never with a token), and
//! revoking it.

use std::collections::HashMap;

use crate::api::extract::{Id, Json};
use api_types::auth::Role;
use api_types::auth::tokens::{
  ConfigApiKey, CreateToken, CreatedToken, ListedToken, Token, UpdateToken,
};
use api_types::events::{Event, TokenChanged};
use axum::Extension;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use tracing::info;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::api::error::ApiError;
use crate::app::AppState;
use crate::auth::keys::PRIMARY;
use crate::auth::proxy::Forwarded;
use crate::auth::sessions::{self, lifetime};
use crate::auth::tokens::{self, NewToken, StoredToken};
use crate::auth::{AnyRole, Authorized, ReadWrite, owner_role, require_interactive};
use crate::config::cidr::parse_list;
use crate::db::{latest, shifted};
use crate::error::ServiceError;

/// The most characters a token's name has.
const NAME_CHARS: usize = 64;

/// The API token routes.
pub fn routes() -> OpenApiRouter<AppState> {
  OpenApiRouter::new()
    .routes(routes!(list, create))
    .routes(routes!(update, revoke))
}

/// The caller's tokens, or everyone's for an administrator, who also sees the configuration's
/// API keys, each token with the role it acts with now. Revoked tokens are not listed.
#[utoipa::path(
  operation_id = "list_tokens",
  get, path = "/tokens", tag = "tokens",
  responses((status = 200, body = Vec<ListedToken>), (status = 401, body = api_types::ErrorBody))
)]
async fn list(
  State(app): State<AppState>,
  caller: Authorized<AnyRole>,
) -> Result<Json<Vec<ListedToken>>, ApiError> {
  let admin = caller.principal.role == Role::Administrator;
  let owner = (!admin).then(|| caller.principal.subject.clone());
  let current = app.config.current();
  let mut owners: HashMap<String, Option<Role>> = HashMap::new();
  let mut listed = Vec::new();
  for token in tokens::list(&app.auth.db, owner)
    .await
    .map_err(ServiceError::internal)?
  {
    let role = match owners.get(&token.owner) {
      Some(role) => *role,
      None => {
        let role = owner_role(&app, &token.owner, &current.values)
          .await
          .map_err(ServiceError::internal)?;
        owners.insert(token.owner.clone(), role);
        role
      }
    };
    listed.push(ListedToken::Api(token.to_api(role)));
  }
  if admin {
    if let Some(primary) = &app.primary_key {
      listed.push(ListedToken::Config(ConfigApiKey {
        name: PRIMARY.to_string(),
        role: primary.role.into(),
        cidr: primary
          .cidrs
          .iter()
          .map(ToString::to_string)
          .collect::<Vec<_>>()
          .join(","),
      }));
    }
    for (name, key) in &current.values.web.authentication.api_keys {
      listed.push(ListedToken::Config(ConfigApiKey {
        name: name.clone(),
        role: key.role.into(),
        cidr: key.cidr.clone(),
      }));
    }
  }
  Ok(Json(listed))
}

/// Creates a token with at most the caller's own role. Its secret is in the answer and is
/// never shown again. Needs a login session: a token cannot make tokens. The groups a trusted
/// proxy forwards for the caller are recorded, since the token acts with no more than its
/// owner's role on each request and the role is read from them. Refused to a caller whose role
/// cannot be read again later.
#[utoipa::path(
  post, path = "/tokens", tag = "tokens", request_body = CreateToken,
  responses(
    (status = 201, body = CreatedToken), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody)
  )
)]
async fn create(
  State(app): State<AppState>,
  caller: Authorized<ReadWrite>,
  forwarded: Option<Extension<Forwarded>>,
  Json(request): Json<CreateToken>,
) -> Result<Response, ApiError> {
  require_interactive(&caller.principal)?;
  check_name(&request.name)?;
  if request.role > caller.principal.role {
    return Err(
      ServiceError::forbidden("A token cannot have a higher role than its creator").into(),
    );
  }
  let expires_at = match (&request.expires_in, request.expires_at) {
    (Some(_), Some(_)) => {
      return Err(ServiceError::bad_request("Specify expiresIn or expiresAt, not both").into());
    }
    (Some(text), None) => {
      let lasts = humantime::parse_duration(text).map_err(|e| {
        ServiceError::invalid("The value of expiresIn is not a duration", e.to_string())
      })?;
      Some(shifted(Utc::now(), lifetime(lasts)))
    }
    (None, at) => at,
  };
  check_expiry(expires_at)?;
  if let Some(cidr) = &request.cidr
    && let Err((element, e)) = parse_list(cidr)
  {
    return Err(
      ServiceError::invalid(
        "The value of cidr is not a list of networks",
        format!("{element}: {e}"),
      )
      .into(),
    );
  }
  let owner = &caller.principal.subject;
  if let Some(Extension(forwarded)) = &forwarded {
    sessions::record_forwarded(&app.auth.db, owner, forwarded)
      .await
      .map_err(ServiceError::internal)?;
  }
  let current = app.config.current();
  let Some(owner_role) = owner_role(&app, owner, &current.values)
    .await
    .map_err(ServiceError::internal)?
  else {
    return Err(
      ServiceError::forbidden(
        "The caller's role cannot be read again on later requests, so its token would not work",
      )
      .into(),
    );
  };
  let (token, secret) = tokens::create(
    &app.auth.db,
    NewToken {
      name: request.name,
      role: request.role,
      owner: caller.principal.subject.clone(),
      cidr: request.cidr,
      expires_at,
    },
  )
  .await
  .map_err(ServiceError::internal)?;
  info!(
    id = %token.id,
    name = token.name,
    by = caller.principal.subject,
    "API token created"
  );
  raise(&app, &token, &caller.principal.subject, true);
  Ok(
    (
      StatusCode::CREATED,
      Json(CreatedToken {
        token: token.to_api(Some(owner_role)),
        secret,
      }),
    )
      .into_response(),
  )
}

/// Renames a token or changes its expiry; the owner's or, for an administrator, anyone's.
/// Needs a login session, so a token cannot put off its own expiry.
#[utoipa::path(
  put, path = "/tokens/{id}", tag = "tokens", request_body = UpdateToken,
  params(("id" = Uuid, Path, description = "the token's id")),
  responses(
    (status = 200, body = Token), (status = 400, body = api_types::ErrorBody),
    (status = 401, body = api_types::ErrorBody), (status = 403, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody)
  )
)]
async fn update(
  State(app): State<AppState>,
  caller: Authorized<AnyRole>,
  Id(id): Id<Uuid>,
  Json(request): Json<UpdateToken>,
) -> Result<Json<Token>, ApiError> {
  require_interactive(&caller.principal)?;
  visible(&app, &caller, id).await?;
  if let Some(name) = &request.name {
    check_name(name)?;
  }
  check_expiry(request.expires_at)?;
  let token = tokens::update(&app.auth.db, id, request.name, request.expires_at)
    .await
    .map_err(ServiceError::internal)?
    .ok_or_else(|| ServiceError::not_found("No such token"))?;
  info!(id = %id, by = caller.principal.subject, "API token changed");
  let owner = owner_role(&app, &token.owner, &app.config.current().values)
    .await
    .map_err(ServiceError::internal)?;
  Ok(Json(token.to_api(owner)))
}

/// Revokes a token, closing the event streams it opened; the owner's or, for an administrator,
/// anyone's. The record is kept a month, then deleted.
#[utoipa::path(
  operation_id = "revoke_token",
  delete, path = "/tokens/{id}", tag = "tokens",
  params(("id" = Uuid, Path, description = "the token's id")),
  responses(
    (status = 204, description = "revoked"), (status = 401, body = api_types::ErrorBody),
    (status = 404, body = api_types::ErrorBody)
  )
)]
async fn revoke(
  State(app): State<AppState>,
  caller: Authorized<AnyRole>,
  Id(id): Id<Uuid>,
) -> Result<StatusCode, ApiError> {
  let token = visible(&app, &caller, id).await?;
  if !tokens::revoke(&app.auth.db, id)
    .await
    .map_err(ServiceError::internal)?
  {
    return Err(ServiceError::not_found("No such token").into());
  }
  info!(id = %id, by = caller.principal.subject, "API token revoked");
  app.live.credentials_changed();
  raise(&app, &token, &caller.principal.subject, false);
  Ok(StatusCode::NO_CONTENT)
}

/// The token `id` when the caller may change it: its owner or an administrator. Anyone else
/// is told it does not exist.
async fn visible(
  app: &AppState,
  caller: &Authorized<AnyRole>,
  id: Uuid,
) -> Result<StoredToken, ApiError> {
  tokens::get(&app.auth.db, id)
    .await
    .map_err(ServiceError::internal)?
    .filter(|token| {
      caller.principal.role == Role::Administrator || token.owner == caller.principal.subject
    })
    .ok_or_else(|| ServiceError::not_found("No such token").into())
}

fn check_name(name: &str) -> Result<(), ApiError> {
  let count = name.chars().count();
  if name.trim().is_empty() || count > NAME_CHARS {
    return Err(
      ServiceError::bad_request(format!("The name must have 1 to {NAME_CHARS} characters")).into(),
    );
  }
  Ok(())
}

fn check_expiry(expires_at: Option<chrono::DateTime<Utc>>) -> Result<(), ApiError> {
  match expires_at {
    Some(at) if at <= Utc::now() => {
      Err(ServiceError::bad_request("The expiry is in the past").into())
    }
    // a later time is not stored in time order, so pruning would take it for an old one
    Some(at) if at > latest() => {
      Err(ServiceError::bad_request("The expiry is after the year 9999").into())
    }
    _ => Ok(()),
  }
}

/// Raises `TokenCreated` or `TokenRevoked` for `token`, done by `by`.
fn raise(app: &AppState, token: &StoredToken, by: &str, created: bool) {
  let changed = TokenChanged {
    version: 0,
    token_id: token.id,
    name: token.name.clone(),
    role: token.role,
    by: by.to_string(),
  };
  app.events.raise(if created {
    Event::TokenCreated(changed)
  } else {
    Event::TokenRevoked(changed)
  });
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use api_types::auth::Role;

  use crate::testing::{OUTSIDE, TRUSTED, TestApp, app, request, with};

  async fn create(app: &TestApp, body: serde_json::Value) -> serde_json::Value {
    let answer = app
      .send(request("POST", "/api/v0/tokens", Some(body)))
      .await;
    assert_eq!(answer.status, 201, "{:?}", answer.body);
    answer.json()
  }

  fn bearer(
    r: axum::http::Request<axum::body::Body>,
    secret: &str,
  ) -> axum::http::Request<axum::body::Body> {
    with(r, "authorization", &format!("Bearer {secret}"))
  }

  #[tokio::test]
  async fn a_token_is_created_used_listed_and_revoked() {
    let app = app(TRUSTED, &[]).await;
    let created = create(&app, json!({ "name": "backup", "role": "ReadOnly" })).await;
    let secret = created["secret"].as_str().unwrap().to_string();
    assert!(secret.starts_with("slsk_") && secret.len() == 45);
    assert_eq!(created["token"]["prefix"], &secret[5..13]);
    assert_eq!(created["token"]["owner"], "network:127.0.0.0/8");
    let me = app
      .send_from(
        OUTSIDE,
        bearer(request("GET", "/api/v0/session", None), &secret),
      )
      .await;
    assert_eq!(me.status, 200);
    let me = me.json();
    let id = created["token"]["id"].as_str().unwrap();
    assert_eq!(me["subject"], format!("token:{id}"));
    assert_eq!(me["via"], json!({ "kind": "apiToken", "id": id }));
    assert_eq!(me["session"], json!(null));
    let listed = async || {
      app
        .send(request("GET", "/api/v0/tokens", None))
        .await
        .json()
    };
    reseek_shares::testing::eventually("the token's use is recorded", async || {
      listed().await[0]["lastUsedIp"] == "192.0.2.1"
    })
    .await;
    assert_eq!(listed().await[0]["source"], "api");
    let renamed = app
      .send(request(
        "PUT",
        &format!("/api/v0/tokens/{id}"),
        Some(json!({ "name": "nightly" })),
      ))
      .await;
    assert_eq!(renamed.json()["name"], "nightly");
    let beyond = app
      .send(request(
        "PUT",
        &format!("/api/v0/tokens/{id}"),
        Some(json!({ "expiresAt": "+10000-01-01T00:00:00Z" })),
      ))
      .await;
    assert_eq!(beyond.status, 400, "an expiry past what is stored in order");
    let not_an_id = app
      .send(request("DELETE", "/api/v0/tokens/abc", None))
      .await;
    assert_eq!(not_an_id.status, 400);
    assert_eq!(not_an_id.json()["error"], "Invalid path");
    let revoked = app
      .send(request("DELETE", &format!("/api/v0/tokens/{id}"), None))
      .await;
    assert_eq!(revoked.status, 204);
    let refused = app
      .send_from(
        OUTSIDE,
        bearer(request("GET", "/api/v0/session", None), &secret),
      )
      .await;
    assert_eq!(refused.status, 401);
    assert_eq!(refused.json()["error"], "token_revoked");
    let listed = listed().await;
    assert!(
      listed
        .as_array()
        .unwrap()
        .iter()
        .all(|t| t["source"] == "config")
    );
  }

  #[tokio::test]
  async fn a_token_can_not_mint_tokens_nor_exceed_its_creators_role() {
    let app = app(TRUSTED, &[]).await;
    let admin = create(&app, json!({ "name": "admin", "role": "Administrator" })).await;
    let secret = admin["secret"].as_str().unwrap();
    let minted = app
      .send_from(
        OUTSIDE,
        bearer(
          request(
            "POST",
            "/api/v0/tokens",
            Some(json!({ "name": "x", "role": "ReadOnly" })),
          ),
          secret,
        ),
      )
      .await;
    assert_eq!(minted.status, 403, "a token is no login session");
    let id = admin["token"]["id"].as_str().unwrap();
    let extended = app
      .send_from(
        OUTSIDE,
        bearer(
          request(
            "PUT",
            &format!("/api/v0/tokens/{id}"),
            Some(json!({ "expiresAt": "2099-01-01T00:00:00Z" })),
          ),
          secret,
        ),
      )
      .await;
    assert_eq!(extended.status, 403, "nor can it put off its own expiry");
    for (body, status) in [
      (json!({ "name": "", "role": "ReadOnly" }), 400),
      (json!({ "name": "x".repeat(65), "role": "ReadOnly" }), 400),
      (
        json!({ "name": "x", "role": "ReadOnly", "expiresIn": "1d", "expiresAt": "2099-01-01T00:00:00Z" }),
        400,
      ),
      (
        json!({ "name": "x", "role": "ReadOnly", "expiresIn": "soon" }),
        400,
      ),
      (
        json!({ "name": "x", "role": "ReadOnly", "expiresAt": "2000-01-01T00:00:00Z" }),
        400,
      ),
      (
        json!({ "name": "x", "role": "ReadOnly", "expiresAt": "+10000-01-01T00:00:00Z" }),
        400,
      ),
      (
        json!({ "name": "x", "role": "ReadOnly", "cidr": "10.0.0.0/33" }),
        400,
      ),
    ] {
      let answer = app
        .send(request("POST", "/api/v0/tokens", Some(body.clone())))
        .await;
      assert_eq!(answer.status, status, "{body}");
    }
  }

  #[tokio::test]
  async fn a_token_is_held_to_its_role_networks_and_expiry() {
    let app = app(
      &format!("{TRUSTED}[web.authentication.local.users.viewer]\npassword = \"look\"\nrole = \"readwrite\"\n"),
      &[],
    )
    .await;
    let login = app
      .send_from(
        OUTSIDE,
        request(
          "POST",
          "/api/v0/session",
          Some(json!({ "username": "viewer", "password": "look" })),
        ),
      )
      .await;
    let cookie = crate::testing::set_cookie(&login.headers, "reseek_session").unwrap();
    let above = app
      .send_from(
        OUTSIDE,
        with(
          with(
            request(
              "POST",
              "/api/v0/tokens",
              Some(json!({ "name": "x", "role": "Administrator" })),
            ),
            "cookie",
            &cookie,
          ),
          "origin",
          "http://localhost",
        ),
      )
      .await;
    assert_eq!(above.status, 403, "no role above the creator's own");
    let narrow = create(
      &app,
      json!({ "name": "lan", "role": "ReadOnly", "cidr": "10.0.0.0/8", "expiresIn": "1h" }),
    )
    .await;
    let secret = narrow["secret"].as_str().unwrap().to_string();
    let away = app
      .send_from(
        OUTSIDE,
        bearer(request("GET", "/api/v0/session", None), &secret),
      )
      .await;
    assert_eq!(away.status, 401);
    let home = app
      .send_from(
        "10.1.2.3:1",
        bearer(request("GET", "/api/v0/session", None), &secret),
      )
      .await;
    assert_eq!(home.status, 200);
    let options = app
      .send_from(
        "10.1.2.3:1",
        bearer(request("GET", "/api/v0/options/view", None), &secret),
      )
      .await;
    assert_eq!(options.status, 403, "a read-only token is no administrator");
    let id = narrow["token"]["id"].as_str().unwrap().to_string();
    app
      .state
      .auth
      .db
      .write(move |conn| {
        conn.execute(
          "UPDATE api_tokens SET expires_at = '2000-01-01T00:00:00.000000Z' WHERE id = ?1",
          [id],
        )
      })
      .await
      .unwrap();
    let expired = app
      .send_from(
        "10.1.2.3:1",
        bearer(request("GET", "/api/v0/session", None), &secret),
      )
      .await;
    assert_eq!(expired.status, 401);
    assert_eq!(expired.json()["error"], "token_expired");
  }

  #[tokio::test]
  async fn a_networks_token_follows_the_configuration() {
    let config = |networks: &str, trusted_role: &str| {
      format!(
        "[web.authentication]\ntrusted_networks = [{networks}]\n\
         trusted_role = \"{trusted_role}\"\n"
      )
    };
    let app = app(&config("\"127.0.0.0/8\"", "administrator"), &[]).await;
    let reload = async |text: String| {
      std::fs::write(app.dir.path().join("config.toml"), text).unwrap();
      app.state.config.reload().await.unwrap();
    };
    let by_network = create(&app, json!({ "name": "lan", "role": "Administrator" })).await;
    let by_network = by_network["secret"].as_str().unwrap().to_string();
    let me = async |secret: &str| {
      app
        .send_from(
          OUTSIDE,
          bearer(request("GET", "/api/v0/session", None), secret),
        )
        .await
    };
    assert_eq!(me(&by_network).await.json()["role"], "Administrator");

    reload(config("\"127.0.0.0/8\"", "readonly")).await;
    assert_eq!(me(&by_network).await.json()["role"], "ReadOnly");
    reload(config("\"10.0.0.0/8\"", "administrator")).await;
    let refused = me(&by_network).await;
    assert_eq!(refused.status, 401, "the network is trusted no more");
    assert_eq!(refused.json()["error"], "token_owner_without_role");
  }

  #[tokio::test]
  async fn a_header_only_proxy_users_tokens_follow_the_groups_it_forwarded() {
    use crate::auth::tokens::{self, NewToken};

    let config = |mapping: &str| {
      format!(
        "[web]\ntrusted_proxies = [\"192.0.2.7/32\"]\n[web.authentication.proxy]\n\
         enabled = true\n[web.authentication.proxy.role_mapping]\n{mapping}"
      )
    };
    let app = app(&config("administrator = [\"admins\"]\n"), &[]).await;
    let reload = async |text: String| {
      std::fs::write(app.dir.path().join("config.toml"), text).unwrap();
      app.state.config.reload().await.unwrap();
    };
    let me = async |secret: &str| {
      app
        .send_from(
          OUTSIDE,
          bearer(request("GET", "/api/v0/session", None), secret),
        )
        .await
    };
    // a token of theirs from before any groups of theirs were recorded
    let (_, older) = tokens::create(
      &app.state.auth.db,
      NewToken {
        name: "older".into(),
        role: Role::ReadOnly,
        owner: "proxy:alice".into(),
        cidr: None,
        expires_at: None,
      },
    )
    .await
    .unwrap();
    assert_eq!(
      me(&older).await.status,
      401,
      "no groups to read a role from"
    );

    // a proxy user who never had a page session
    let by_proxy = app
      .send_from(
        "192.0.2.7:1",
        with(
          with(
            request(
              "POST",
              "/api/v0/tokens",
              Some(json!({ "name": "proxied", "role": "Administrator" })),
            ),
            "x-authentik-username",
            "alice",
          ),
          "x-authentik-groups",
          "admins",
        ),
      )
      .await;
    assert_eq!(by_proxy.status, 201, "{:?}", by_proxy.body);
    let secret = by_proxy.json()["secret"].as_str().unwrap().to_string();
    assert_eq!(me(&secret).await.json()["role"], "Administrator");
    assert_eq!(
      me(&older).await.json()["role"],
      "ReadOnly",
      "resolves again"
    );

    reload(config("readonly = [\"admins\"]\n")).await;
    assert_eq!(me(&secret).await.json()["role"], "ReadOnly");
    reload(config("readwrite = [\"staff\"]\n")).await;
    let refused = me(&secret).await;
    assert_eq!(refused.status, 401, "their groups give no role now");
    assert_eq!(refused.json()["error"], "token_owner_without_role");
  }

  #[tokio::test]
  async fn a_token_is_refused_while_its_owners_way_of_signing_in_is_off() {
    let config = |enabled: bool| {
      format!(
        "{TRUSTED}[web.authentication.local]\nenabled = {enabled}\n\
         [web.authentication.local.users.viewer]\npassword = \"look\"\nrole = \"readwrite\"\n"
      )
    };
    let app = app(&config(true), &[]).await;
    let login = app
      .send_from(
        OUTSIDE,
        request(
          "POST",
          "/api/v0/session",
          Some(json!({ "username": "viewer", "password": "look" })),
        ),
      )
      .await;
    let cookie = crate::testing::set_cookie(&login.headers, "reseek_session").unwrap();
    let made = app
      .send_from(
        OUTSIDE,
        with(
          with(
            request(
              "POST",
              "/api/v0/tokens",
              Some(json!({ "name": "script", "role": "ReadOnly" })),
            ),
            "cookie",
            &cookie,
          ),
          "origin",
          "http://localhost",
        ),
      )
      .await;
    assert_eq!(made.status, 201, "{:?}", made.body);
    let secret = made.json()["secret"].as_str().unwrap().to_string();
    let reload = async |text: String| {
      std::fs::write(app.dir.path().join("config.toml"), text).unwrap();
      app.state.config.reload().await.unwrap();
    };
    let me = async || {
      app
        .send_from(
          OUTSIDE,
          bearer(request("GET", "/api/v0/session", None), &secret),
        )
        .await
    };
    assert_eq!(me().await.status, 200);
    reload(config(false)).await;
    let refused = me().await;
    assert_eq!(refused.status, 401, "its owner can sign in no way now");
    assert_eq!(refused.json()["error"], "token_owner_without_role");
    reload(config(true)).await;
    assert_eq!(me().await.status, 200);
  }

  #[tokio::test]
  async fn the_list_shows_the_role_a_token_acts_with() {
    let viewer = |role: &str| {
      format!(
        "{TRUSTED}[web.authentication.local.users.viewer]\npassword = \"look\"\nrole = \"{role}\"\n"
      )
    };
    let app = app(&viewer("readwrite"), &[]).await;
    let reload = async |text: String| {
      std::fs::write(app.dir.path().join("config.toml"), text).unwrap();
      app.state.config.reload().await.unwrap();
    };
    let login = app
      .send_from(
        OUTSIDE,
        request(
          "POST",
          "/api/v0/session",
          Some(json!({ "username": "viewer", "password": "look" })),
        ),
      )
      .await;
    let cookie = crate::testing::set_cookie(&login.headers, "reseek_session").unwrap();
    let made = app
      .send_from(
        OUTSIDE,
        with(
          with(
            request(
              "POST",
              "/api/v0/tokens",
              Some(json!({ "name": "script", "role": "ReadWrite" })),
            ),
            "cookie",
            &cookie,
          ),
          "origin",
          "http://localhost",
        ),
      )
      .await;
    assert_eq!(made.status, 201, "{:?}", made.body);
    assert_eq!(made.json()["token"]["role"], "ReadWrite");
    let listed = async || {
      let all = app
        .send(request("GET", "/api/v0/tokens", None))
        .await
        .json();
      let token = all
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "script")
        .unwrap()
        .clone();
      (token["role"].clone(), token["grantedRole"].clone())
    };
    assert_eq!(listed().await, (json!("ReadWrite"), json!("ReadWrite")));
    reload(viewer("readonly")).await;
    assert_eq!(listed().await, (json!("ReadOnly"), json!("ReadWrite")));
    reload(TRUSTED.to_string()).await;
    assert_eq!(
      listed().await,
      (json!(null), json!("ReadWrite")),
      "refused while its owner has no role"
    );
  }
}
