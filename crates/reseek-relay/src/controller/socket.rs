//! The agent socket as the controller reads and writes it: its frames and its failure, whatever
//! carries them. The HTTP layer opens the socket and hands it over in these terms.

use bytes::Bytes;
use futures_util::{Sink, Stream};

/// A frame of an agent's socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
  /// a text frame, which carries every message of the relay protocol
  Text(String),
  /// a binary frame, which the controller ignores
  Binary(Bytes),
  /// a ping
  Ping(Bytes),
  /// a pong
  Pong(Bytes),
  /// the close frame, with its code and reason when it gives them
  Close(Option<CloseFrame>),
}

/// The code and reason a socket is closed with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseFrame {
  /// the close code
  pub code: u16,
  /// why it closed
  pub reason: String,
}

/// Why an agent's socket failed: the error of what carries it.
#[derive(Debug)]
pub struct SocketError(pub Box<dyn std::error::Error + Send + Sync>);

impl std::fmt::Display for SocketError {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    self.0.fmt(f)
  }
}

/// The socket an agent is served on: its frames in, frames out.
pub trait AgentSocket:
  Stream<Item = Result<Frame, SocketError>> + Sink<Frame, Error = SocketError> + Unpin + Send
{
}

impl<T> AgentSocket for T where
  T: Stream<Item = Result<Frame, SocketError>> + Sink<Frame, Error = SocketError> + Unpin + Send
{
}
