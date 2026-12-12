//! The body of an answer a service builds itself, such as the event stream, a file or a picture:
//! the HTTP layer sends it as it is, inside an `http::Response` or on its own.

use std::convert::Infallible;
use std::io;

use bytes::Bytes;
use futures_util::{Stream, TryStreamExt};
use http_body::Frame;
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, Empty, Full, StreamBody};

/// The body of every answer a service builds itself. A read that fails ends it with the error.
pub type Streamed = UnsyncBoxBody<Bytes, io::Error>;

/// The body of an answer that carries nothing, such as a 304 or the answer to a HEAD.
pub fn empty() -> Streamed {
  Empty::new()
    .map_err(|never: Infallible| match never {})
    .boxed_unsync()
}

/// The body that sends `bytes` whole.
pub fn whole(bytes: impl Into<Bytes>) -> Streamed {
  Full::new(bytes.into())
    .map_err(|never: Infallible| match never {})
    .boxed_unsync()
}

/// The body that sends what `stream` yields, piece by piece.
pub fn streamed<S>(stream: S) -> Streamed
where
  S: Stream<Item = Result<Bytes, io::Error>> + Send + 'static,
{
  StreamBody::new(stream.map_ok(Frame::data)).boxed_unsync()
}
