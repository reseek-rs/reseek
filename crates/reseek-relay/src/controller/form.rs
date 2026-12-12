//! A form an agent uploads, as the controller reads it: each part's name and filename, then its
//! bytes as they arrive, taken from the request only as the controller asks for them, so a call
//! is checked before its form is read and a large part is never held whole.

use bytes::Bytes;
use futures_util::stream::{BoxStream, Fuse};
use futures_util::{Stream, StreamExt};

/// What a form is made of, in the order it arrives: a part, then its bytes, then its end, then
/// the next part.
pub enum Piece {
  /// a part begins
  Part(Part),
  /// the next bytes of the part begun last
  Bytes(Bytes),
  /// the part begun last ends, before anything after it is read
  End,
}

/// How a part of a form names itself.
pub struct Part {
  /// the part's name
  pub name: Option<String>,
  /// the filename it gives
  pub file_name: Option<String>,
}

/// A form that could not be read.
#[derive(Debug)]
pub struct FormError {
  /// what the agent is answered with
  pub answer: String,
  /// the error behind it
  pub error: Box<dyn std::error::Error + Send + Sync>,
}

impl std::fmt::Display for FormError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    self.error.fmt(f)
  }
}

/// A form an agent uploads, read part by part.
pub struct Form {
  pieces: Fuse<BoxStream<'static, Result<Piece, FormError>>>,
  /// the bytes of the current part were all read
  ended: bool,
  /// the part that ended the bytes of the one before, read but not handed out yet
  next: Option<Part>,
}

impl Form {
  /// The form whose pieces `pieces` yields.
  pub fn new(pieces: impl Stream<Item = Result<Piece, FormError>> + Send + 'static) -> Self {
    Self {
      pieces: pieces.boxed().fuse(),
      ended: false,
      next: None,
    }
  }

  /// The next part, past the bytes of the one before that were not read; `None` at the end.
  pub(super) async fn next_part(&mut self) -> Result<Option<Part>, FormError> {
    if let Some(part) = self.next.take() {
      self.ended = false;
      return Ok(Some(part));
    }
    while let Some(piece) = self.pieces.next().await {
      if let Piece::Part(part) = piece? {
        self.ended = false;
        return Ok(Some(part));
      }
    }
    Ok(None)
  }

  /// The next bytes of the current part; `None` at its end.
  pub(super) async fn chunk(&mut self) -> Result<Option<Bytes>, FormError> {
    if self.ended || self.next.is_some() {
      return Ok(None);
    }
    match self.pieces.next().await.transpose()? {
      Some(Piece::Bytes(bytes)) => Ok(Some(bytes)),
      Some(Piece::End) | None => {
        self.ended = true;
        Ok(None)
      }
      Some(Piece::Part(part)) => {
        self.next = Some(part);
        Ok(None)
      }
    }
  }
}
