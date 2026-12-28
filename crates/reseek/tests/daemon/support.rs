//! What the tests of more than one domain ask of the daemon's answers to peers.

use std::net::SocketAddr;
use std::sync::Arc;

use reseek::testing::TestApp;
use reseek::testing::soulseek::Server;
use reseek_peers::Edges;
use soulseek_client::soulseek_proto::server::{GetPeerAddressResponse, UserStatus};
use soulseek_client::soulseek_proto::{ServerRequest, ServerResponse, UserPresence};

/// Where [`reporting`]'s server says every user is.
pub const REPORTED: &str = "198.51.100.7";

/// A server that says every user is online, not privileged, sharing nothing and at [`REPORTED`].
pub async fn reporting() -> Server {
  Server::start(reported).await
}

/// What [`reporting`]'s server answers `request` beside what every server here does.
pub fn reported(request: &ServerRequest) -> Vec<ServerResponse> {
  match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: REPORTED.parse().unwrap(),
        port: 2234,
        obfuscation: None,
      })]
    }
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  }
}

/// The peer at `ip`, on the port Soulseek clients listen on.
pub fn from(ip: &str) -> SocketAddr {
  format!("{ip}:2234").parse().unwrap()
}

/// The answers to peers of the daemon `app`.
pub fn edges(app: &TestApp) -> Arc<Edges> {
  app.state.peers.clone()
}

/// Every metric of `app` as the exposition writes it.
pub fn exposed(app: &TestApp) -> String {
  let metrics = app.state.telemetry.metrics();
  reseek_telemetry::registry::text(&metrics.registry.families())
}
