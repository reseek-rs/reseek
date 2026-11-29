//! A scripted Soulseek server on loopback, for what the daemon does with a session: it accepts
//! every login, answers our own statistics and privileges, answers the other requests as the
//! test's script says, hands on every request it reads, and sends or closes when told.
//! [`next_frame`] reads what the daemon writes to a scripted peer.

use reseek_shares::testing::eventually;
use soulseek_client::soulseek_proto;
use std::net::Ipv4Addr;
use std::time::Duration;

use soulseek_client::session::State as ClientState;
use soulseek_proto::frame::{self, FrameKind};
use soulseek_proto::server::{
  CheckPrivilegesResponse, ExcludedSearchPhrases, LoginResponse, UserData, UserStatistics,
  UserStats, UserStatus, WatchUserResponse, WatchedUser,
};
use soulseek_proto::{Limits, Secret, ServerRequest, ServerResponse, UserPresence};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use super::TestApp;

/// The name [`Server::login`] logs in as.
pub const US: &str = "me";

/// How long [`Server::received`] waits, longer than the client waits for an answer.
const RECEIVED_WITHIN: Duration = Duration::from_secs(8);

/// A daemon to log in to a [`Server`], with the `config.toml` `config`: it listens for peers on
/// a loopback port of its own, since tests run at once, and asks no router to forward it.
pub async fn app(config: &str) -> TestApp {
  app_with(config, &[]).await
}

/// [`app`] with the environment `env` as well.
pub async fn app_with(config: &str, env: &[(&str, &str)]) -> TestApp {
  let port = super::ports::free_port().to_string();
  let mut all = vec![
    ("RESEEK_SLSK_LISTEN_IP_ADDRESS", "127.0.0.1"),
    ("RESEEK_SLSK_LISTEN_PORT", port.as_str()),
    ("RESEEK_SLSK_PORT_MAPPING", "false"),
  ];
  all.extend_from_slice(env);
  super::app(config, &all).await
}

enum Control {
  Send(Vec<ServerResponse>),
  Close,
}

/// The server: one connection at a time, the next accepted once the one before closed.
pub struct Server {
  /// the loopback port it listens on
  pub port: u16,
  requests: mpsc::UnboundedReceiver<ServerRequest>,
  control: mpsc::UnboundedSender<Control>,
}

impl Server {
  /// A server answering each request with what `script` gives for it, besides the login and
  /// the statistics and privileges requests, which it answers itself.
  pub async fn start(
    script: impl FnMut(&ServerRequest) -> Vec<ServerResponse> + Send + 'static,
  ) -> Self {
    Self::serving(script, true).await
  }

  /// [`Server::start`] whose `script` answers the statistics requests too, so a test can hold
  /// some back.
  pub async fn start_scripting_statistics(
    script: impl FnMut(&ServerRequest) -> Vec<ServerResponse> + Send + 'static,
  ) -> Self {
    Self::serving(script, false).await
  }

  async fn serving(
    mut script: impl FnMut(&ServerRequest) -> Vec<ServerResponse> + Send + 'static,
    statistics: bool,
  ) -> Self {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, requests) = mpsc::unbounded_channel();
    let (control, mut controls) = mpsc::unbounded_channel();
    tokio::spawn(async move {
      while let Ok((stream, _)) = listener.accept().await {
        if !serve(stream, &mut script, statistics, &sent, &mut controls).await {
          return;
        }
      }
    });
    Self {
      port,
      requests,
      control,
    }
  }

  /// A server that answers nothing but what every server here does.
  pub async fn silent() -> Self {
    Self::start(|_| Vec::new()).await
  }

  /// A server that watches every user asked for and says each is online.
  pub async fn watching() -> Self {
    Self::start(|request| match request {
      ServerRequest::WatchUser(asked) => vec![ServerResponse::WatchUser(WatchUserResponse {
        username: asked.username.clone(),
        user: Some(WatchedUser {
          status: UserPresence::Online,
          stats: UserStats::default(),
          country_code: Some(String::new()),
        }),
      })],
      ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
        username: asked.username.clone(),
        presence: UserPresence::Online,
        is_privileged: false,
      })],
      _ => Vec::new(),
    })
    .await
  }

  /// Whether `username` is unwatched within a moment, skipping the other requests.
  pub async fn unwatches(&mut self, username: &str) -> bool {
    self
      .receives(Duration::from_millis(200), |request| {
        matches!(request, ServerRequest::UnwatchUser(asked) if asked.username == username)
      })
      .await
  }

  /// Logs the client of `app` in as [`US`].
  pub async fn login(&self, app: &TestApp) {
    let client = app.state.network.client();
    client
      .reconfigure(|config| config.server("127.0.0.1", self.port))
      .await
      .unwrap();
    client.connect(US, "secret").await.unwrap();
  }

  /// Closes the connection, for a client that connects again by itself, which may be under way
  /// before it could be seen disconnected.
  pub fn close(&self) {
    self.control.send(Control::Close).unwrap();
  }

  /// Closes the connection and waits until the client of `app` is disconnected.
  pub async fn drop_session(&self, app: &TestApp) {
    self.close();
    let client = app.state.network.client();
    eventually(
      "the client never noticed the closed connection",
      async || client.state() == ClientState::Disconnected,
    )
    .await;
  }

  /// Sends `messages` to the client in one write.
  pub fn send(&self, messages: Vec<ServerResponse>) {
    self.control.send(Control::Send(messages)).unwrap();
  }

  /// Waits until the daemon of `app` has handled the client events raised by what was sent
  /// before: they are handled in order, so the phrases to exclude sent after them, once taken,
  /// were handled after them.
  pub async fn sent_handled(&self, app: &TestApp) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static MARKERS: AtomicUsize = AtomicUsize::new(0);
    let phrase = format!("marker{}", MARKERS.fetch_add(1, Ordering::SeqCst));
    self.send(vec![ServerResponse::ExcludedSearchPhrases(
      ExcludedSearchPhrases {
        phrases: vec![phrase.clone()],
      },
    )]);
    eventually("the client's events were never handled", async || {
      app.state.network.excluded_phrases().contains(&phrase)
    })
    .await;
  }

  /// The next request `pick` takes, skipping the others; panics when none comes in time.
  pub async fn received<T>(&mut self, pick: impl Fn(&ServerRequest) -> Option<T>) -> T {
    tokio::time::timeout(RECEIVED_WITHIN, async {
      loop {
        let request = self.requests.recv().await.expect("the server stopped");
        if let Some(picked) = pick(&request) {
          return picked;
        }
      }
    })
    .await
    .expect("the request never came")
  }

  /// Whether the client of `app` sent a request `is` before now, skipping the others. It sends
  /// a marker request now and reads up to it, since the client writes its requests in order.
  pub async fn sent_by_now(&mut self, app: &TestApp, is: impl Fn(&ServerRequest) -> bool) -> bool {
    const MARKER: &str = "the test's marker";
    let client = app.state.network.client();
    client.users().unwatch(MARKER).await.unwrap();
    self
      .received(|request| match request {
        ServerRequest::UnwatchUser(asked) if asked.username == MARKER => Some(false),
        request if is(request) => Some(true),
        _ => None,
      })
      .await
  }

  /// Whether a request `is` comes within `wait`, skipping the others.
  pub async fn receives(&mut self, wait: Duration, is: impl Fn(&ServerRequest) -> bool) -> bool {
    tokio::time::timeout(wait, async {
      loop {
        match self.requests.recv().await {
          Some(request) if is(&request) => return true,
          Some(_) => {}
          None => return false,
        }
      }
    })
    .await
    .unwrap_or(false)
  }
}

/// Serves one connection until it closes, answering the statistics requests itself when
/// `statistics`; false when the test is done with the server.
async fn serve(
  mut stream: TcpStream,
  script: &mut (impl FnMut(&ServerRequest) -> Vec<ServerResponse> + Send),
  statistics: bool,
  sent: &mpsc::UnboundedSender<ServerRequest>,
  controls: &mut mpsc::UnboundedReceiver<Control>,
) -> bool {
  let mut buffer = Vec::new();
  loop {
    while let Some((_, consumed)) =
      frame::split(FrameKind::Server, &buffer, &Limits::DEFAULT).unwrap()
    {
      let frame: Vec<u8> = buffer.drain(..consumed).collect();
      let request = ServerRequest::decode(&frame).unwrap();
      let mut answers = always(&request, statistics);
      answers.extend(script(&request));
      if !answers.is_empty() && stream.write_all(&encoded(&answers)).await.is_err() {
        return true;
      }
      if sent.send(request).is_err() {
        return false;
      }
    }
    let mut chunk = [0; 4096];
    tokio::select! {
      read = stream.read(&mut chunk) => match read {
        Ok(read) if read > 0 => buffer.extend_from_slice(&chunk[..read]),
        _ => return true,
      },
      control = controls.recv() => match control {
        Some(Control::Send(messages)) => {
          if stream.write_all(&encoded(&messages)).await.is_err() {
            return true;
          }
        }
        Some(Control::Close) => return true,
        None => return false,
      },
    }
  }
}

fn encoded(messages: &[ServerResponse]) -> Vec<u8> {
  messages.iter().flat_map(ServerResponse::encode).collect()
}

/// What every server here answers: the login, our privileges and, when `statistics`, any user's
/// statistics, which the daemon asks for after each login.
fn always(request: &ServerRequest, statistics: bool) -> Vec<ServerResponse> {
  match request {
    ServerRequest::Login(_) => vec![ServerResponse::Login(LoginResponse::Success {
      greeting: "welcome".into(),
      ip: Ipv4Addr::new(203, 0, 113, 7),
      hash: Secret::new("0123456789abcdef0123456789abcdef"),
      is_supporter: false,
    })],
    ServerRequest::GetUserStats(asked) if statistics => {
      vec![ServerResponse::GetUserStats(UserStatistics {
        username: asked.username.clone(),
        stats: UserStats::default(),
      })]
    }
    ServerRequest::CheckPrivileges => {
      vec![ServerResponse::CheckPrivileges(CheckPrivilegesResponse {
        seconds_remaining: 0,
      })]
    }
    _ => Vec::new(),
  }
}

/// Reads frames of `kind` from `stream` into `buffer` and returns the next one whole.
pub async fn next_frame(
  stream: &mut tokio::net::TcpStream,
  buffer: &mut Vec<u8>,
  kind: soulseek_proto::frame::FrameKind,
) -> Vec<u8> {
  use tokio::io::AsyncReadExt;
  loop {
    let split = soulseek_proto::frame::split(kind, buffer, &soulseek_proto::Limits::DEFAULT);
    if let Some((_, consumed)) = split.unwrap() {
      return buffer.drain(..consumed).collect();
    }
    let mut chunk = [0; 4096];
    let read = stream.read(&mut chunk).await.unwrap();
    assert!(read > 0, "the daemon closed the connection");
    buffer.extend_from_slice(&chunk[..read]);
  }
}

/// `username` as a room's member list has an online user.
pub fn member(username: &str) -> UserData {
  UserData {
    username: username.into(),
    status: UserPresence::Online,
    stats: UserStats::default(),
    slots_full: false,
    country_code: String::new(),
  }
}

/// A download of `a.flac` from bob as the client reports it while queued here, for a test of
/// what takes the client's snapshots; the test sets the fields it looks at.
pub fn transfer_snapshot() -> soulseek_client::transfer::Transfer {
  use soulseek_client::transfer::{Direction, State, Transfer};
  Transfer {
    direction: Direction::Download,
    username: "bob".into(),
    filename: "a.flac".into(),
    token: 1,
    remote_token: None,
    state: State::QueuedLocally,
    size: 100,
    start_offset: 0,
    bytes_transferred: 0,
    bytes_remaining: 100,
    percent_complete: 0.0,
    average_speed: 0.0,
    current_speed: 0.0,
    start_time: None,
    end_time: None,
    elapsed_time: None,
    remaining_time: None,
    address: None,
    closed_by_peer: None,
    error: None,
  }
}
