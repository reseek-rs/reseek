//! A user on soulfind whose peer side a test scripts, for what a real client does not do on cue.

use soulseek_client::soulseek_proto;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use soulseek_client::Config;
use soulseek_proto::init::{FileTransferInit, PeerInit};
use soulseek_proto::{InitMessage, PeerConnectionType};
use tokio::net::TcpListener;

use super::PATIENCE;
use super::peer::PeerSide;
use super::soulfind::{Soulfind, User};
use super::transfers::content;

/// A user on soulfind whose peer side the test scripts: soulfind gives out the port of a
/// listener of the test's as the user's own.
pub struct Scripted {
  pub user: User,
  listener: TcpListener,
}

impl Scripted {
  pub async fn start(server: &Arc<Soulfind>) -> Self {
    // soulfind gives out a loopback user's address as the host's LAN address
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)).await.unwrap();
    let options = Config::builder()
      .listener(false)
      .advertised_port(listener.local_addr().unwrap().port());
    Self {
      user: server.login("peer", options).await,
      listener,
    }
  }

  pub fn name(&self) -> &str {
    &self.user.username
  }

  /// The daemon's next message connection to the peer, past its introduction.
  pub async fn connected(&self) -> PeerSide {
    let (stream, _) = tokio::time::timeout(PATIENCE, self.listener.accept())
      .await
      .expect("the daemon connects")
      .unwrap();
    let mut side = PeerSide::new(stream);
    let InitMessage::PeerInit(PeerInit {
      connection_type, ..
    }) = side.read_init().await
    else {
      panic!("the daemon introduces itself");
    };
    assert_eq!(connection_type, PeerConnectionType::Peer);
    side
  }
}

/// A message connection to the daemon listening on `listen`, introduced as `username`, from
/// `from`; `None` when this machine cannot send from that address.
pub async fn introduced(listen: u16, username: &str, from: Ipv4Addr) -> Option<PeerSide> {
  let socket = tokio::net::TcpSocket::new_v4().unwrap();
  socket.bind(SocketAddr::from((from, 0))).ok()?;
  let stream = socket
    .connect(SocketAddr::from((Ipv4Addr::LOCALHOST, listen)))
    .await
    .unwrap();
  let mut side = PeerSide::new(stream);
  let hello = InitMessage::PeerInit(PeerInit {
    username: username.into(),
    connection_type: PeerConnectionType::Peer,
    token: 0,
  });
  side.send(&hello.encode()).await;
  Some(side)
}

/// Connects to the daemon as `peer` for the transfer `token`, reads where it asks to start,
/// checks it is `start`, and sends the file of `size` bytes from there. The daemon takes a
/// transfer connection only from the address the server gives for the user, so it comes from there.
pub async fn send_from(daemon: SocketAddr, peer: &Scripted, token: u32, start: u64, size: usize) {
  let given = peer.user.client.users().address(peer.name()).await;
  let socket = tokio::net::TcpSocket::new_v4().unwrap();
  socket
    .bind(SocketAddr::from((given.unwrap().ip(), 0)))
    .unwrap();
  let mut transfer = PeerSide::new(socket.connect(daemon).await.unwrap());
  let mut init = InitMessage::PeerInit(PeerInit {
    username: peer.name().into(),
    connection_type: PeerConnectionType::Transfer,
    token: 0,
  })
  .encode();
  init.extend(FileTransferInit { token }.encode());
  transfer.send(&init).await;
  let offset = u64::from_le_bytes(transfer.raw(8).await.try_into().unwrap());
  assert_eq!(offset, start);
  transfer.send(&content(size)[start as usize..]).await;
  transfer.closed().await;
}
