//! The error the API's handlers answer with: a [`ServiceError`] sent as a response, whose body
//! is always `{ "error", "detail" }`.

use std::ops::Deref;

use api_types::ErrorBody;
use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::error::ServiceError;

/// A [`ServiceError`] on its way out as a response. Every error a handler meets converts into it
/// with `?`.
#[derive(Debug)]
pub struct ApiError(ServiceError);

impl ApiError {
  /// [`ServiceError::bad_request`].
  pub fn bad_request(error: impl Into<String>) -> Self {
    ServiceError::bad_request(error).into()
  }

  /// [`ServiceError::invalid`].
  pub fn invalid(error: impl Into<String>, detail: impl Into<String>) -> Self {
    ServiceError::invalid(error, detail).into()
  }

  /// [`ServiceError::unsupported_media`].
  pub fn unsupported_media(error: impl Into<String>) -> Self {
    ServiceError::unsupported_media(error).into()
  }

  /// [`ServiceError::unauthorized`].
  pub fn unauthorized(error: impl Into<String>) -> Self {
    ServiceError::unauthorized(error).into()
  }

  /// [`ServiceError::upgrade_required`].
  pub fn upgrade_required(error: impl Into<String>) -> Self {
    ServiceError::upgrade_required(error).into()
  }

  /// [`ServiceError::forbidden`].
  pub fn forbidden(error: impl Into<String>) -> Self {
    ServiceError::forbidden(error).into()
  }

  /// [`ServiceError::disabled`].
  pub fn disabled(error: impl Into<String>, detail: impl Into<String>) -> Self {
    ServiceError::disabled(error, detail).into()
  }

  /// [`ServiceError::rate_limited`].
  pub fn rate_limited() -> Self {
    ServiceError::rate_limited().into()
  }

  /// [`ServiceError::busy`].
  pub fn busy(error: impl Into<String>) -> Self {
    ServiceError::busy(error).into()
  }

  /// [`ServiceError::request_timeout`].
  pub fn request_timeout(error: impl Into<String>) -> Self {
    ServiceError::request_timeout(error).into()
  }

  /// [`ServiceError::method_not_allowed`].
  pub fn method_not_allowed() -> Self {
    ServiceError::method_not_allowed().into()
  }

  /// [`ServiceError::too_many`].
  pub fn too_many(error: impl Into<String>) -> Self {
    ServiceError::too_many(error).into()
  }

  /// [`ServiceError::not_found`].
  pub fn not_found(error: impl Into<String>) -> Self {
    ServiceError::not_found(error).into()
  }

  /// [`ServiceError::offline`].
  pub fn offline(username: &str) -> Self {
    ServiceError::offline(username).into()
  }

  /// [`ServiceError::too_large`].
  pub fn too_large(error: impl Into<String>) -> Self {
    ServiceError::too_large(error).into()
  }

  /// [`ServiceError::range_not_satisfiable`].
  pub fn range_not_satisfiable(error: impl Into<String>) -> Self {
    ServiceError::range_not_satisfiable(error).into()
  }

  /// [`ServiceError::conflict`].
  pub fn conflict(error: impl Into<String>, detail: Option<String>) -> Self {
    ServiceError::conflict(error, detail).into()
  }

  /// [`ServiceError::upstream`].
  pub fn upstream(error: impl Into<String>, detail: Option<String>) -> Self {
    ServiceError::upstream(error, detail).into()
  }

  /// [`ServiceError::gateway_timeout`].
  pub fn gateway_timeout(error: impl Into<String>) -> Self {
    ServiceError::gateway_timeout(error).into()
  }

  /// [`ServiceError::unavailable`].
  pub fn unavailable(detail: Option<String>) -> Self {
    ServiceError::unavailable(detail).into()
  }

  /// [`ServiceError::withheld`].
  pub fn withheld() -> Self {
    ServiceError::withheld().into()
  }

  /// [`ServiceError::topic_forbidden`].
  pub fn topic_forbidden(topic: &str) -> Self {
    ServiceError::topic_forbidden(topic).into()
  }

  /// [`ServiceError::service_unavailable`].
  pub fn service_unavailable(error: impl Into<String>) -> Self {
    ServiceError::service_unavailable(error).into()
  }

  /// [`ServiceError::internal`].
  pub fn internal(error: impl std::fmt::Display) -> Self {
    ServiceError::internal(error).into()
  }

  /// [`ServiceError::logged_with`].
  pub fn logged_with(self, detail: impl Into<String>) -> Self {
    Self(self.0.logged_with(detail))
  }

  /// [`ServiceError::logged`].
  pub fn logged(self) -> Self {
    Self(self.0.logged())
  }

  /// [`ServiceError::into_body`].
  pub fn into_body(self) -> ErrorBody {
    self.0.into_body()
  }
}

// handlers read what went wrong through the service error, so each accessor exists once
impl Deref for ApiError {
  type Target = ServiceError;

  fn deref(&self) -> &ServiceError {
    &self.0
  }
}

impl<E: Into<ServiceError>> From<E> for ApiError {
  fn from(error: E) -> Self {
    Self(error.into())
  }
}

impl IntoResponse for ApiError {
  fn into_response(self) -> Response {
    let error = self.0;
    let status = error.status();
    // the request's span, which every handler runs in, names the request
    match (error.reason(), error.is_logged()) {
      (_, true) => {}
      (Some(reason), false) => tracing::error!(%status, error = reason, "request failed"),
      (None, false) => {
        let detail = error.logged_detail();
        tracing::debug!(%status, error = error.message(), detail, "request refused");
      }
    }
    let retry_after = error.retry_after();
    let mut response = (status, Json(error.into_body())).into_response();
    if let Some(seconds) = retry_after {
      response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    if status == StatusCode::UNAUTHORIZED {
      response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
  }
}
