//! The client of a request as the checks of a credential see it: its address, the host it asked
//! for and whether it spoke HTTPS.

use std::net::IpAddr;

/// The client of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Client {
  /// the client's address; a request over the unix socket comes from `127.0.0.1`
  pub ip: IpAddr,
  /// the host the request was sent to, without its port
  pub host: Option<String>,
  /// the host the request was sent to as the client wrote it, with any port
  pub authority: Option<String>,
  /// whether the client spoke HTTPS, to the daemon or to the proxy in front
  pub https: bool,
}
