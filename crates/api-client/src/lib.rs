//! A typed client of reseek's HTTP API and its event stream, over the same `api-types` the
//! daemon answers with, so a test or a tool and the daemon cannot disagree about a field.
//!
//! [`Client`] has a method for every API call a test or tool makes, named after what it does and
//! documented with its route; the relay agent's own routes are left to the agent. A call that is the same for downloads and uploads takes the direction, and a route that
//! answers in two forms, or as headers alone, has a method for each. [`Client::live`] opens the
//! event stream, which reconnects with `Last-Event-ID` on its own. A call that is answered with
//! an error returns [`Error::Api`] with the status and the error body.
//!
//! ```no_run
//! # async fn example() -> api_client::Result<()> {
//! let client = api_client::Client::new("http://127.0.0.1:5030").await?;
//! client.login("admin", "hunter2").await?;
//! let state = client.application().await?;
//! println!("connected: {}", state.server.state.is_connected());
//! # Ok(())
//! # }
//! ```

#![warn(missing_docs)]

mod application;
mod events;
mod files;
mod live;
mod messaging;
mod options;
mod profile;
mod relay;
mod relay_socket;
mod searches;
mod session;
mod shares;
mod telemetry;
mod transfers;
mod users;

use std::sync::Arc;

use api_types::ErrorBody;
use bytes::Bytes;
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub use files::LocalFile;
pub use live::{Live, LiveEvent, LiveStream};
pub use relay_socket::{RelayReceived, RelaySocket};

/// What a call that failed failed with.
#[derive(Debug, thiserror::Error)]
pub enum Error {
  /// the request could not be sent, or the answer not read
  #[error(transparent)]
  Http(#[from] reqwest::Error),
  /// the daemon answered with an error
  #[error("{status}: {}", body.error)]
  Api {
    /// the status
    status: StatusCode,
    /// the error body
    body: ErrorBody,
  },
  /// the daemon answered with a status this client did not expect and no error body, such as
  /// the empty 404 of a route that does not exist
  #[error("{status}: {text}")]
  Unexpected {
    /// the status
    status: StatusCode,
    /// the body as text
    text: String,
  },
  /// the answer is not the JSON the call returns
  #[error("the answer is not what the call returns: {0}")]
  Decode(#[from] serde_json::Error),
  /// the query could not be written
  #[error("the query could not be written: {0}")]
  Query(#[from] serde_html_form::ser::Error),
  /// the base URL is not one
  #[error("not a base URL: {0}")]
  Base(String),
  /// the TLS settings could not be made: reading the certificate authorities failed, or the TLS
  /// library refused the settings
  #[error("the TLS settings could not be made: {0}")]
  Tls(String),
  /// the relay socket could not be opened, written or read
  #[error("relay socket: {0}")]
  Socket(String),
}

impl Error {
  /// The status the daemon answered with, when it answered.
  pub fn status(&self) -> Option<StatusCode> {
    match self {
      Error::Api { status, .. } | Error::Unexpected { status, .. } => Some(*status),
      Error::Http(e) => e.status(),
      _ => None,
    }
  }
}

/// The answer of a call.
pub type Result<T> = std::result::Result<T, Error>;

/// How the client says who it is, besides the session cookie [`Client::login`] keeps.
#[derive(Clone)]
pub enum Credential {
  /// an API token or an API key, sent as `Authorization: Bearer`
  Bearer(String),
  /// an API key, sent as `X-API-Key`
  ApiKey(String),
}

/// Names the kind of credential and never the secret.
impl std::fmt::Debug for Credential {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    let kind = match self {
      Credential::Bearer(_) => "Bearer",
      Credential::ApiKey(_) => "ApiKey",
    };
    f.debug_tuple(kind).field(&"<redacted>").finish()
  }
}

/// A client of one daemon. Cloning gives another handle to the same connections and cookies.
#[derive(Clone)]
pub struct Client {
  http: reqwest::Client,
  /// the TLS settings of `http`, for the relay socket
  tls: Arc<rustls::ClientConfig>,
  /// the daemon's base URL with its URL base, without a trailing `/`
  base: Arc<str>,
  credential: Option<Credential>,
}

impl Client {
  /// A client of the daemon at `base`, such as `http://127.0.0.1:5030` or
  /// `https://example.net/reseek`, keeping the cookies the daemon sets. HTTPS trusts the
  /// certificate authorities built in and the system's.
  pub async fn new(base: &str) -> Result<Self> {
    let parsed = url::Url::parse(base).map_err(|e| Error::Base(format!("{base}: {e}")))?;
    if !matches!(parsed.scheme(), "http" | "https") {
      return Err(Error::Base(format!("{base}: not http or https")));
    }
    // the system's store is read from disk
    let roots = tokio::task::spawn_blocking(reseek_tls::roots)
      .await
      .map_err(|e| Error::Tls(format!("the certificate authorities were not read: {e}")))?;
    let tls = reseek_tls::client_config(roots).map_err(|e| Error::Tls(e.to_string()))?;
    // a request a session cookie authenticates must name this site as its origin, which it
    // is: the client holds the cookie itself
    let origin = parsed.origin().ascii_serialization();
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
      reqwest::header::ORIGIN,
      origin
        .parse()
        .map_err(|_| Error::Base(format!("{base}: no origin")))?,
    );
    let tls = Arc::new(tls);
    let http = reqwest::Client::builder()
      .tls_backend_preconfigured((*tls).clone())
      .default_headers(headers)
      .cookie_store(true)
      .redirect(reqwest::redirect::Policy::none())
      .build()?;
    Ok(Self {
      http,
      tls,
      base: base.trim_end_matches('/').into(),
      credential: None,
    })
  }

  /// The same client sending `credential` with every request.
  pub fn with_credential(mut self, credential: Credential) -> Self {
    self.credential = Some(credential);
    self
  }

  /// A request for `route`, with the credential.
  fn request(&self, method: Method, route: &Route) -> RequestBuilder {
    let mut url = format!("{}/api/v0{}", self.base, route.path);
    if !route.query.is_empty() {
      url.push('?');
      url.push_str(&route.query.join("&"));
    }
    let request = self.http.request(method, url);
    match &self.credential {
      Some(Credential::Bearer(token)) => request.bearer_auth(token),
      Some(Credential::ApiKey(key)) => request.header("x-api-key", key),
      None => request,
    }
  }

  fn get(&self, route: Route) -> RequestBuilder {
    self.request(Method::GET, &route)
  }

  fn post(&self, route: Route) -> RequestBuilder {
    self.request(Method::POST, &route)
  }

  fn put(&self, route: Route) -> RequestBuilder {
    self.request(Method::PUT, &route)
  }

  fn patch(&self, route: Route) -> RequestBuilder {
    self.request(Method::PATCH, &route)
  }

  fn delete(&self, route: Route) -> RequestBuilder {
    self.request(Method::DELETE, &route)
  }
}

/// The characters a path segment keeps as they are: those `encodeURIComponent` keeps.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
  .remove(b'-')
  .remove(b'_')
  .remove(b'.')
  .remove(b'!')
  .remove(b'~')
  .remove(b'*')
  .remove(b'\'')
  .remove(b'(')
  .remove(b')');

/// A route under `/api/v0`, built a segment at a time, each segment percent-encoded once.
#[derive(Clone, Debug, Default)]
struct Route {
  path: String,
  query: Vec<String>,
}

impl Route {
  /// The route of fixed segments `path`, such as `transfers/downloads`.
  fn new(path: &str) -> Self {
    Self {
      path: format!("/{path}"),
      query: Vec::new(),
    }
  }

  /// The route with fixed segments appended.
  fn then(mut self, path: &str) -> Self {
    self.path.push('/');
    self.path.push_str(path);
    self
  }

  /// The route with one segment of any text appended.
  fn segment(mut self, text: &str) -> Self {
    self.path.push('/');
    self.path.extend(utf8_percent_encode(text, SEGMENT));
    self
  }

  /// The route with a name the daemon also takes as `?key=`, which a name of dots alone is
  /// sent as, since a path segment cannot hold `.` or `..`; `_` stands in the path.
  fn named(self, key: &str, name: &str) -> Self {
    if !name.is_empty() && name.chars().all(|c| c == '.') {
      let mut route = self.segment("_");
      route
        .query
        .push(format!("{key}={}", utf8_percent_encode(name, SEGMENT)));
      return route;
    }
    self.segment(name)
  }

  /// The route with a username, sent as `?username=` when a path cannot hold it.
  fn user(self, username: &str) -> Self {
    self.named("username", username)
  }

  /// The route with a room name, sent as `?roomName=` when a path cannot hold it.
  fn room(self, room: &str) -> Self {
    self.named("roomName", room)
  }

  /// The route with `query`'s fields as query parameters, a list as its parameter repeated.
  fn query<Q: Serialize>(mut self, query: &Q) -> Result<Self> {
    let text = serde_html_form::to_string(query)?;
    if !text.is_empty() {
      self.query.push(text);
    }
    Ok(self)
  }
}

/// Sends `request` and returns the answer when it is a success or a redirection: a 304 answers
/// a call that had nothing to do, a 302 sends a browser on.
async fn send(request: RequestBuilder) -> Result<Response> {
  let response = request.send().await?;
  let status = response.status();
  if status.is_success() || status.is_redirection() {
    return Ok(response);
  }
  Err(refused(response).await)
}

/// The error an answer that is no success carries: its error body, or its text when it has
/// none.
async fn refused(response: Response) -> Error {
  let status = response.status();
  let text = match response.text().await {
    Ok(text) => text,
    Err(e) => return Error::Http(e),
  };
  match serde_json::from_str::<ErrorBody>(&text) {
    Ok(body) => Error::Api { status, body },
    Err(_) => Error::Unexpected { status, text },
  }
}

/// The answer read as JSON.
async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
  let bytes = send(request).await?.bytes().await?;
  Ok(serde_json::from_slice(&bytes)?)
}

/// The answer's status, its body ignored.
async fn status(request: RequestBuilder) -> Result<StatusCode> {
  Ok(send(request).await?.status())
}

/// The call succeeded.
async fn done(request: RequestBuilder) -> Result<()> {
  send(request).await.map(drop)
}

/// The query that checks a change against the options' `revision`, or makes no check without
/// one.
fn checked(revision: Option<&str>) -> api_types::options::RevisionQuery {
  api_types::options::RevisionQuery {
    revision: revision.map(str::to_string),
  }
}

/// The answer's body as it is.
async fn bytes(request: RequestBuilder) -> Result<Bytes> {
  Ok(send(request).await?.bytes().await?)
}

/// A binary answer: a JSON header, then the bytes it describes.
#[derive(Clone, Debug)]
pub struct Framed<T> {
  /// what the bytes are
  pub header: T,
  /// the bytes after the header
  pub body: Bytes,
}

/// A binary answer read as a four-byte little-endian header length, the header as JSON, and the
/// bytes it describes.
async fn framed<T: DeserializeOwned>(request: RequestBuilder) -> Result<Framed<T>> {
  let mut body = send(request).await?.bytes().await?;
  let short = || <serde_json::Error as serde::de::Error>::custom("the answer ends in its header");
  let length = body.get(..4).ok_or_else(short)?;
  let length = u32::from_le_bytes(length.try_into().expect("four bytes")) as usize;
  let rest = body.split_off(4);
  let header = rest.get(..length).ok_or_else(short)?;
  Ok(Framed {
    header: serde_json::from_slice(header)?,
    body: rest.slice(length..),
  })
}

/// The answer's body as text.
async fn text(request: RequestBuilder) -> Result<String> {
  Ok(send(request).await?.text().await?)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn segments_are_encoded_once_and_dot_names_go_in_the_query() {
    let route = Route::new("users").user("a/b c+%").then("browse");
    assert_eq!(route.path, "/users/a%2Fb%20c%2B%25/browse");
    let dots = Route::new("users").user("..").then("browse");
    assert_eq!(dots.path, "/users/_/browse");
    assert_eq!(dots.query, ["username=.."]);
    let room = Route::new("rooms/joined").room("Caf\u{e9}").then("users");
    assert_eq!(room.path, "/rooms/joined/Caf%C3%A9/users");
  }
}
