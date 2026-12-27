//! Binding the listeners: HTTP on each configured address, HTTPS unless it is off, and the
//! unix domain socket when one is configured.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio_rustls::TlsAcceptor;
use tracing::info;

use super::{Peer, Transport, tls};
use reseek_config::Web;

/// Every bound listener, not yet accepting.
pub struct Listeners {
  http: Vec<TcpListener>,
  https: Option<(Vec<TcpListener>, TlsAcceptor)>,
  #[cfg(unix)]
  unix: Option<(tokio::net::UnixListener, PathBuf)>,
}

/// One listener, accepting.
pub(super) enum Accept {
  Http(TcpListener),
  Https(TcpListener, TlsAcceptor),
  #[cfg(unix)]
  Unix(tokio::net::UnixListener, PathBuf),
}

/// A new connection.
pub(super) enum Connection {
  Plain(TcpStream, Peer),
  Tls(TcpStream, TlsAcceptor, Peer),
  #[cfg(unix)]
  Unix(tokio::net::UnixStream),
}

/// Binds every listener `web` asks for. A listener that cannot be bound fails the start.
pub async fn bind(web: &Web) -> Result<Listeners, String> {
  let mut http = Vec::new();
  let ips = addresses(web.ip_address.as_deref())?;
  for &ip in &ips {
    let listener = tcp(ip, web.port, &ips)?;
    info!(url = %url("http", &listener), "Listening for HTTP requests");
    http.push(listener);
  }
  let https = if web.https.disabled {
    None
  } else {
    let ips = addresses(web.https.ip_address.as_deref())?;
    let acceptor = TlsAcceptor::from(Arc::new(tls::server_config(&web.https, &ips)?));
    let mut listeners = Vec::new();
    for &ip in &ips {
      let listener = tcp(ip, web.https.port, &ips)?;
      info!(url = %url("https", &listener), "Listening for HTTPS requests");
      listeners.push(listener);
    }
    Some((listeners, acceptor))
  };
  #[cfg(unix)]
  let unix = match &web.socket {
    Some(path) => Some((unix_socket(path)?, path.clone())),
    None => None,
  };
  #[cfg(not(unix))]
  if let Some(path) = &web.socket {
    tracing::warn!(path = %path.display(), "unix domain sockets are not supported on this platform; web.socket ignored");
  }
  Ok(Listeners {
    http,
    https,
    #[cfg(unix)]
    unix,
  })
}

impl Listeners {
  /// Where requests are taken: the URL of each HTTP listener, then of each HTTPS one, then
  /// `unix:` and the socket's path.
  pub fn urls(&self) -> Vec<String> {
    let https = self.https.iter().flat_map(|(listeners, _)| listeners);
    let mut urls: Vec<String> = self.http.iter().map(|l| url("http", l)).collect();
    urls.extend(https.map(|l| url("https", l)));
    #[cfg(unix)]
    if let Some((_, path)) = &self.unix {
      urls.push(format!("unix:{}", path.display()));
    }
    urls
  }

  pub(super) fn into_accepts(self) -> Vec<Accept> {
    let mut accepts: Vec<Accept> = self.http.into_iter().map(Accept::Http).collect();
    if let Some((listeners, acceptor)) = self.https {
      accepts.extend(
        listeners
          .into_iter()
          .map(|l| Accept::Https(l, acceptor.clone())),
      );
    }
    #[cfg(unix)]
    if let Some((listener, path)) = self.unix {
      accepts.push(Accept::Unix(listener, path));
    }
    accepts
  }
}

impl Accept {
  pub(super) async fn next(&mut self) -> std::io::Result<Connection> {
    match self {
      Self::Http(listener) => {
        let (stream, remote) = listener.accept().await?;
        Ok(Connection::Plain(
          stream,
          Peer {
            remote: Some(remote),
            transport: Transport::Plain,
          },
        ))
      }
      Self::Https(listener, acceptor) => {
        let (stream, remote) = listener.accept().await?;
        let peer = Peer {
          remote: Some(remote),
          transport: Transport::Tls,
        };
        Ok(Connection::Tls(stream, acceptor.clone(), peer))
      }
      #[cfg(unix)]
      Self::Unix(listener, _) => {
        let (stream, _) = listener.accept().await?;
        Ok(Connection::Unix(stream))
      }
    }
  }

  /// Stops listening; the unix socket's file is removed.
  pub(super) fn close(self) {
    #[cfg(unix)]
    if let Self::Unix(listener, path) = self {
      drop(listener);
      if let Err(e) = std::fs::remove_file(&path) {
        tracing::warn!(path = %path.display(), error = %e, "unix domain socket file not removed");
      }
    }
  }
}

/// The addresses of a configured list, as `config::addresses::list` reads it.
fn addresses(list: Option<&str>) -> Result<Vec<IpAddr>, String> {
  reseek_config::addresses::list(list).map_err(|item| format!("`{item}` is not an IP address"))
}

/// The URL `listener` is reached at, with the port it is bound to, which the system picked
/// when the configuration asked for port 0.
fn url(scheme: &str, listener: &TcpListener) -> String {
  match listener.local_addr() {
    Ok(address) => format!("{scheme}://{address}/"),
    Err(e) => format!("{scheme}://(address unknown: {e})/"),
  }
}

/// The most connections waiting to be accepted, as `TcpListener::bind` asks for.
const BACKLOG: u32 = 1024;

/// Listens on `ip`, one of `all` the addresses of its list. An IPv6 listener takes IPv4
/// connections too where the system has it so, and would then clash with an IPv4 address of
/// the same list, so beside one it takes IPv6 only.
fn tcp(ip: IpAddr, port: u16, all: &[IpAddr]) -> Result<TcpListener, String> {
  let addr = SocketAddr::new(ip, port);
  let listen = || {
    let socket = match ip {
      IpAddr::V4(_) => TcpSocket::new_v4()?,
      IpAddr::V6(_) => {
        let socket = TcpSocket::new_v6()?;
        if all.iter().any(IpAddr::is_ipv4) {
          socket2::SockRef::from(&socket).set_only_v6(true)?;
        }
        socket
      }
    };
    // a restart binds again while the old listener's connections are still closing
    #[cfg(not(windows))]
    socket.set_reuseaddr(true)?;
    socket.bind(addr)?;
    socket.listen(BACKLOG)
  };
  listen().map_err(|e: std::io::Error| format!("could not listen on {addr}: {e}"))
}

/// Binds the unix socket at `path` with mode 0660. A socket file nothing listens on any more is
/// removed first; one something still listens on fails the bind.
#[cfg(unix)]
fn unix_socket(path: &std::path::Path) -> Result<tokio::net::UnixListener, String> {
  use std::os::unix::fs::PermissionsExt;
  if path.exists() {
    match std::os::unix::net::UnixStream::connect(path) {
      Ok(_) => {
        return Err(format!(
          "could not listen on {}: something is listening there",
          path.display()
        ));
      }
      Err(_) => {
        info!(path = %path.display(), "removing a stale unix domain socket");
        std::fs::remove_file(path)
          .map_err(|e| format!("could not remove the stale socket {}: {e}", path.display()))?;
      }
    }
  }
  let listener = tokio::net::UnixListener::bind(path)
    .map_err(|e| format!("could not listen on {}: {e}", path.display()))?;
  std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))
    .map_err(|e| format!("could not set the mode of {}: {e}", path.display()))?;
  info!(path = %path.display(), "Listening for HTTP requests on unix domain socket (UDS)");
  Ok(listener)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[tokio::test]
  async fn every_ipv4_and_every_ipv6_address_listen_on_one_port() {
    let all: Vec<IpAddr> = vec!["0.0.0.0".parse().unwrap(), "::".parse().unwrap()];
    let v4 = tcp(all[0], 0, &all).unwrap();
    let port = v4.local_addr().unwrap().port();
    let v6 = tcp(all[1], port, &all).unwrap();
    for address in ["127.0.0.1", "::1"] {
      TcpStream::connect((address, port)).await.unwrap();
    }
    drop((v4, v6));
  }

  #[cfg(unix)]
  #[tokio::test]
  async fn a_stale_socket_file_is_replaced_and_a_live_one_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reseek.sock");
    let stale = std::os::unix::net::UnixListener::bind(&path).unwrap();
    drop(stale);
    let live = unix_socket(&path).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
      std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
      0o660
    );
    assert!(unix_socket(&path).unwrap_err().contains("listening"));
    drop(live);
  }
}
