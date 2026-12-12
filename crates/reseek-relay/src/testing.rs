//! The agent's end of a socket the controller serves, for the tests of the controller and of the
//! daemon around it: the frames a test sends the controller as the agent `nas`, and the frames
//! it reads back.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};

use api_types::relay::{RELAY_PROTOCOL, RelayEnvelope, RelayMessage};
use futures_util::{Sink, Stream};
use reseek_shares::Shares;
use reseek_shares::testing::PATIENCE;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use uuid::Uuid;

use crate::{Controller, Frame, SocketError};
use reseek_core::live::Revalidate;
use reseek_relay_proto::credential::{Key, Purpose};
use reseek_relay_proto::frames;

/// The device `nas` logs in from.
pub const DEVICE: Uuid = Uuid::from_u128(0x1a2b3c4d_0000_4000_8000_000000000001);

/// A socket whose frames the test sends and reads.
struct Fake {
  frames: mpsc::Receiver<Result<Frame, SocketError>>,
  sent: mpsc::Sender<Frame>,
  stall: Arc<Stall>,
}

/// Whether a socket takes frames, as a socket whose agent may stop reading it.
#[derive(Default)]
pub struct Stall {
  /// takes no frame while set
  pub on: AtomicBool,
  /// set once a frame waited to be taken
  pub waited: AtomicBool,
}

impl Stream for Fake {
  type Item = Result<Frame, SocketError>;

  fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
    self.frames.poll_recv(cx)
  }
}

impl Sink<Frame> for Fake {
  type Error = SocketError;

  fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SocketError>> {
    if self.stall.on.load(Ordering::Relaxed) {
      self.stall.waited.store(true, Ordering::Relaxed);
      return Poll::Pending;
    }
    Poll::Ready(Ok(()))
  }

  fn start_send(self: Pin<&mut Self>, item: Frame) -> Result<(), SocketError> {
    self
      .sent
      .try_send(item)
      .map_err(|e| SocketError(Box::new(e)))
  }

  fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SocketError>> {
    Poll::Ready(Ok(()))
  }

  fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), SocketError>> {
    Poll::Ready(Ok(()))
  }
}

/// The next frame the socket writes, waited for.
pub async fn frame(from: &mut mpsc::Receiver<Frame>) -> Frame {
  tokio::time::timeout(PATIENCE, from.recv())
    .await
    .expect("the socket writes a frame")
    .expect("the socket is open")
}

/// Whether `message` is the controller's ping.
pub fn is_ping(message: &Frame) -> bool {
  matches!(message, Frame::Text(_)) && read(message) == RelayMessage::Ping {}
}

/// The next frame the socket writes other than its pings, waited for.
pub async fn next(from: &mut mpsc::Receiver<Frame>) -> Frame {
  loop {
    let message = frame(from).await;
    if !is_ping(&message) {
      return message;
    }
  }
}

/// The text frame that carries `message`.
pub fn text(message: RelayMessage) -> Result<Frame, SocketError> {
  let envelope = RelayEnvelope {
    v: RELAY_PROTOCOL,
    id: None,
    message,
  };
  Ok(Frame::Text(serde_json::to_string(&envelope).unwrap()))
}

/// The message the text frame `message` carries.
pub fn read(message: &Frame) -> RelayMessage {
  let Frame::Text(text) = message else {
    panic!("not a text frame: {message:?}");
  };
  frames::decode(text).unwrap().message
}

/// The frames sent to a socket, what it wrote, and the task serving it.
pub type Served = (
  mpsc::Sender<Result<Frame, SocketError>>,
  mpsc::Receiver<Frame>,
  JoinHandle<()>,
);

/// A socket of `controller`'s from `address`, served on a task of its own and logged in as
/// `nas` with `secret`, opened with a credential that keeps letting it in.
pub async fn log_in(controller: &Arc<Controller>, address: IpAddr, secret: &str) -> Served {
  log_in_while(controller, address, secret, Arc::new(AtomicBool::new(true))).await
}

/// [`log_in`] with a credential that lets the agent in while `admitted` holds.
pub async fn log_in_while(
  controller: &Arc<Controller>,
  address: IpAddr,
  secret: &str,
  admitted: Arc<AtomicBool>,
) -> Served {
  let schema = Some(Shares::schema_version());
  let (to_socket, mut from_socket, served) = send_login(
    controller,
    address,
    secret,
    schema,
    Some(DEVICE),
    admitted,
    Arc::default(),
  )
  .await;
  assert!(matches!(
    read(&next(&mut from_socket).await),
    RelayMessage::LoginOk { .. }
  ));
  (to_socket, from_socket, served)
}

/// A socket of `controller`'s from `address`, served on a task of its own, that answered its
/// challenge as `nas` with `secret`, the share schema `shares_schema` and the device id
/// `device_id`, opened with a credential that lets the agent in while `admitted` holds, and
/// taking frames as `stall` says.
pub async fn send_login(
  controller: &Arc<Controller>,
  address: IpAddr,
  secret: &str,
  shares_schema: Option<u32>,
  device_id: Option<Uuid>,
  admitted: Arc<AtomicBool>,
  stall: Arc<Stall>,
) -> Served {
  let (to_socket, frames) = mpsc::channel(64);
  let (sent, mut from_socket) = mpsc::channel(1024);
  let recheck: Revalidate = Arc::new(move || {
    let admitted = admitted.load(Ordering::Relaxed);
    Box::pin(async move {
      admitted
        .then_some(())
        .ok_or(api_types::live::ByeReason::Unauthorized)
    })
  });
  let served = tokio::spawn(controller.clone().serve_socket(
    Fake {
      frames,
      sent,
      stall,
    },
    address,
    recheck,
  ));
  let RelayMessage::Challenge { token, .. } = read(&next(&mut from_socket).await) else {
    panic!("no challenge");
  };
  let credential = Key::derive(secret, "nas").credential(Purpose::Login, &token);
  let login = RelayMessage::Login {
    agent: "nas".into(),
    credential,
    version: reseek_core::version::info().current,
    shares_schema,
    device_id,
    capabilities: Vec::new(),
  };
  to_socket.send(text(login)).await.unwrap();
  (to_socket, from_socket, served)
}

/// The id of the next file info request the socket sends, waited for.
pub async fn file_info_request(from: &mut mpsc::Receiver<Frame>) -> Uuid {
  loop {
    let Frame::Text(text) = next(from).await else {
      continue;
    };
    let envelope = frames::decode(&text).unwrap();
    if matches!(envelope.message, RelayMessage::FileInfoRequest { .. }) {
      return envelope.id.unwrap();
    }
  }
}

/// The agent's answer `id` to a file info request.
pub fn file_info(id: Uuid, exists: bool, length: u64) -> Result<Frame, SocketError> {
  let answer = frames::encode(Some(id), RelayMessage::FileInfo { exists, length });
  Ok(Frame::Text(answer))
}
