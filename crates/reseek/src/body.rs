//! The body of an answer that is a stream of bytes: the HTTP layer sends it as it is, inside
//! an `http::Response` or on its own.

use std::io;

use bytes::Bytes;
use futures_util::{Stream, TryStreamExt};
use http_body::Frame;
use http_body_util::combinators::UnsyncBoxBody;
use http_body_util::{BodyExt, StreamBody};

/// The body of every answer that is a stream of bytes, such as the event stream. A read that
/// fails ends it with the error.
pub type Streamed = UnsyncBoxBody<Bytes, io::Error>;

/// The body that sends what `stream` yields, piece by piece.
pub fn streamed<S>(stream: S) -> Streamed
where
  S: Stream<Item = Result<Bytes, io::Error>> + Send + 'static,
{
  StreamBody::new(stream.map_ok(Frame::data)).boxed_unsync()
}
