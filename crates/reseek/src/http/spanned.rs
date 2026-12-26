//! A response body that keeps its request's span open until the last of it is sent, so the span
//! covers the whole answer and what the body does as it is read is inside it.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use hyper::body::{Frame, SizeHint};
use tracing::Span;

/// `body`, read inside `span`.
pub fn within(span: Span, body: Body) -> Body {
  Body::new(Spanned { body, span })
}

struct Spanned {
  body: Body,
  span: Span,
}

impl HttpBody for Spanned {
  type Data = Bytes;
  type Error = axum::Error;

  fn poll_frame(
    mut self: Pin<&mut Self>,
    cx: &mut Context<'_>,
  ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
    let this = &mut *self;
    let _entered = this.span.enter();
    Pin::new(&mut this.body).poll_frame(cx)
  }

  fn is_end_stream(&self) -> bool {
    self.body.is_end_stream()
  }

  fn size_hint(&self) -> SizeHint {
    self.body.size_hint()
  }
}
