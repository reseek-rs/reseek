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

#[cfg(test)]
mod tests {
  use reseek_shares::testing::logged;

  use super::*;

  fn sent(error: ServiceError) -> (Response, String) {
    logged(|| ApiError::from(error).into_response())
  }

  #[test]
  fn a_failure_is_logged_as_an_error_with_the_reason_it_does_not_send() {
    let (response, log) = sent(ServiceError::internal("the disk is full"));
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let line = log.lines().next().unwrap();
    assert!(
      line.contains("ERROR") && line.contains("the disk is full"),
      "{log}"
    );
  }

  #[test]
  fn a_refusal_is_logged_for_debugging_with_the_detail_meant_for_the_log() {
    let refusal = ServiceError::bad_request("Unknown token").logged_with("token named by id");
    let (_, log) = sent(refusal);
    let line = log.lines().next().unwrap();
    assert!(
      line.contains("DEBUG") && line.contains("token named by id"),
      "{log}"
    );
  }

  #[test]
  fn an_error_its_handler_logged_is_not_logged_again() {
    let (_, log) = sent(ServiceError::internal("told already").logged());
    assert_eq!(log, "");
  }

  #[test]
  fn busy_tells_the_client_to_try_again_in_a_second() {
    let (response, _) = sent(ServiceError::busy("The queue is full"));
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(response.headers()[header::RETRY_AFTER], "1");
  }
}
