//! The error the API's handlers answer with: a [`ServiceError`] sent as a response, whose body
//! is always `{ "error", "detail" }`.

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use reseek_core::error::ServiceError;

/// A [`ServiceError`] on its way out as a response. Every error a handler meets converts into it
/// with `?`.
#[derive(Debug)]
pub struct ApiError(ServiceError);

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
    let range_of = error.range_of();
    let mut response = (status, Json(error.into_body())).into_response();
    if let Some(seconds) = retry_after {
      response
        .headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    if let Some(size) = range_of {
      let range = HeaderValue::try_from(format!("bytes */{size}"))
        .expect("a unit and a number are a valid header value");
      response.headers_mut().insert(header::CONTENT_RANGE, range);
    }
    if status == StatusCode::UNAUTHORIZED {
      response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
  }
}
