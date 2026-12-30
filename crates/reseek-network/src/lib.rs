//! The daemon's side of the Soulseek network: the client built from the options, the watchdog
//! that keeps it connected, the router forwarding our peer port and whether other users can
//! connect to us.
//!
//! [`Network`] owns the client. The engines reach the network through [`Network::client`]; the
//! server connection is started and ended through [`Network::connect`],
//! [`Network::disconnect`] and [`Network::stop`].

#![warn(missing_docs)]

mod mapping;
pub mod options;
mod reachability;
#[cfg(feature = "testing")]
pub mod testing;
pub mod watchdog;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api_types::state::UserStatistics;
use cascade::{Loaded, Watcher};
use chrono::Utc;
use reseek_config::Options;
use reseek_core::state::StateOwner;
use reseek_shares::Shares;
use reseek_shares::lock;
use reseek_transfer_records::shown::ShownSpeeds;
use reseek_transfer_records::speed::Global;
use soulseek_client::config::ConfigBuilder;
use soulseek_client::handler::Handler;
use soulseek_client::{Client, Config, Error as ClientError, Events};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use tracing::{Instrument, debug, info, info_span, warn};

use mapping::{NatPmp, PortMapper, Upnp};
use reachability::Reachability;
use watchdog::Watchdog;

/// How long our own statistics and privileges are kept before a search response fetches them
/// again.
const STATISTICS_FOR: Duration = Duration::from_secs(4 * 3600);

/// The message the client is disconnected with at shutdown.
const SHUTTING_DOWN: &str = "Shutting down";

/// Why the daemon itself ended the server session, kept until the disconnect it asked for is
/// handled so that what follows the disconnect knows not to reconnect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Intent {
  /// someone asked to disconnect
  #[error("disconnected by the user")]
  User,
  /// the daemon is stopping
  #[error("the application is shutting down")]
  Shutdown,
  /// the session ends to log in again with new credentials
  #[error("logging in again with new credentials")]
  Relogin,
}

/// The username and password to log in with, when both are set and not empty.
pub fn credentials(soulseek: &reseek_config::Soulseek) -> Option<(&str, &str)> {
  let username = soulseek.username.as_deref().filter(|u| !u.is_empty())?;
  let password = soulseek.password.as_deref().filter(|p| !p.is_empty())?;
  Some((username, password))
}

/// Says that the daemon does not connect for want of credentials.
pub fn warn_no_credentials() {
  warn!(
    "Not connecting to the Soulseek server; the username or password is not set. Saving both \
     connects."
  );
}

/// What asking to connect did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connected {
  /// the client was not trying to connect and now is
  Started,
  /// the client was already trying and starts over at once instead of waiting out its back-off
  Restarted,
}

/// A running search of ours that asks users, known to the answers while it lives.
pub struct UserSearch {
  searches: Arc<Mutex<HashMap<u32, Vec<String>>>>,
  token: u32,
}

impl Drop for UserSearch {
  fn drop(&mut self) {
    lock(&self.searches).remove(&self.token);
  }
}

/// The client and what keeps it connected.
pub struct Network {
  client: Client,
  watchdog: Watchdog,
  state: StateOwner,
  /// the phrases the server asks our search responses to leave out, as it last sent them
  excluded: Mutex<Arc<[String]>>,
  /// when our own statistics were last fetched; held while they are fetched
  statistics: tokio::sync::Mutex<Option<Instant>>,
  /// held from reading whether we take private room invitations until the server has it, so
  /// the server ends with the value set last
  invitations: tokio::sync::Mutex<()>,
  /// the client's events, until the task that follows them takes them
  events: Mutex<Option<Events>>,
  /// why the daemon asked the client to end a session, by the session's number, until its end
  /// is handled
  intents: Mutex<BTreeMap<u64, Intent>>,
  /// the task following the client's events
  following: Mutex<Option<JoinHandle<()>>>,
  /// the users each of our running searches of users asks, by token
  user_searches: Arc<Mutex<HashMap<u32, Vec<String>>>>,
  /// tells that task to end once it has handled every event raised so far
  drained: CancellationToken,
  /// the router forwarding our peer port
  mapper: PortMapper,
  /// whether other users can connect to us
  reachability: Arc<Reachability>,
  /// held while the client's options are patched, so an option change and a switch of the
  /// speed limits each read the other's outcome
  reconfiguring: tokio::sync::Mutex<()>,
  /// the global upload and download speed limits in force
  speeds: Global,
  /// the speed each running transfer shows
  shown: Arc<ShownSpeeds>,
  /// the configuration the client's options were last patched from, which a session that
  /// begins runs with
  applied: Mutex<Arc<Loaded<Options>>>,
}

impl Network {
  /// A disconnected client with the options `config` gives, answering other users with
  /// `answers`, and a watchdog that is off and connects once `shares` are initialized. Fails
  /// only for options that did not pass validation.
  pub fn new(
    config: &Watcher<Options>,
    answers: impl Handler,
    shares: &Shares,
    state: StateOwner,
    shutdown: CancellationToken,
  ) -> Result<Arc<Self>, String> {
    let startup = config.current();
    let alternative = state.current().alternative_speed_limits;
    let speeds = Global::new(&startup.values, alternative);
    let client_config = options::settings(&startup.values)?
      .apply(Config::builder())
      .build()
      .map_err(|e| e.to_string())?;
    let listen = (client_config.listen_address(), client_config.listen_port());
    // the configuration was checked above, and the handler changes nothing that is checked
    let client_config = ConfigBuilder::from(client_config)
      .handler(answers)
      .build()
      .expect("the client configuration was checked");
    let client = Client::new(client_config);
    let events = client.events();
    let reachability = Arc::new(Reachability::new(
      state.clone(),
      client.inbound_connections(),
      listen.0,
    ));
    let mapper = PortMapper::new(
      vec![Box::new(Upnp::default()), Box::new(NatPmp::default())],
      startup.values.soulseek.port_mapping,
      listen.0,
      listen.1,
    );
    let watchdog = Watchdog::new(
      client.clone(),
      config.clone(),
      state.clone(),
      shares.initialization(),
      shutdown,
    );
    Ok(Arc::new(Self {
      client,
      watchdog,
      state,
      excluded: Mutex::new(Arc::from(Vec::new())),
      statistics: tokio::sync::Mutex::new(None),
      invitations: tokio::sync::Mutex::new(()),
      reconfiguring: tokio::sync::Mutex::new(()),
      speeds,
      shown: Arc::default(),
      applied: Mutex::new(startup.clone()),
      events: Mutex::new(Some(events)),
      intents: Mutex::default(),
      following: Mutex::new(None),
      user_searches: Arc::default(),
      drained: CancellationToken::new(),
      mapper,
      reachability,
    }))
  }

  /// Knows our search `token` as one asking `users` while the returned guard lives, so our own
  /// search that asked us is answered.
  pub fn user_search(&self, token: u32, users: Vec<String>) -> UserSearch {
    lock(&self.user_searches).insert(token, users);
    UserSearch {
      searches: self.user_searches.clone(),
      token,
    }
  }

  /// Whether our running search `token` asks `username`.
  pub fn own_search_asks(&self, token: u32, username: &str) -> bool {
    lock(&self.user_searches)
      .get(&token)
      .is_some_and(|users| users.iter().any(|user| user == username))
  }

  /// A response came for our search `token`, which says other users can reach us.
  pub fn search_answered(&self, token: u32) {
    self.reachability.search_answered(token);
  }

  /// The Soulseek client, for the operations the engines start.
  pub fn client(&self) -> &Client {
    &self.client
  }

  /// Held while the client's options are patched.
  pub fn reconfiguring(&self) -> &tokio::sync::Mutex<()> {
    &self.reconfiguring
  }

  /// The global upload and download speed limits, which every transfer asks after its own.
  pub fn speeds(&self) -> &Global {
    &self.speeds
  }

  /// The speed each running transfer shows.
  pub fn shown_speeds(&self) -> Arc<ShownSpeeds> {
    self.shown.clone()
  }

  /// The loop that keeps the server connection up.
  pub fn watchdog(&self) -> &Watchdog {
    &self.watchdog
  }

  /// The phrases the server asks our search responses to leave out.
  pub fn excluded_phrases(&self) -> Arc<[String]> {
    lock(&self.excluded).clone()
  }

  /// The client's events, taken once by the task that follows them; `None` once taken.
  pub fn take_events(&self) -> Option<Events> {
    lock(&self.events).take()
  }

  /// Canceled once the client is stopped, when the task following its events ends after it has
  /// handled every event raised so far. A child of the network's own, so a caller can wait on it
  /// but cannot cancel it.
  pub fn drained(&self) -> CancellationToken {
    self.drained.child_token()
  }

  /// Keeps `task`, which follows the client's events, so a stop waits for it to end. Called
  /// once: [`Network::take_events`] hands the events out once, so there is no second follower
  /// to replace the first.
  pub fn keep_follower(&self, task: JoinHandle<()>) {
    *lock(&self.following) = Some(task);
  }

  /// Starts asking the router to forward our peer port and judging whether other users can
  /// connect to us, until `shutdown`; called once, before anything connects.
  pub fn follow_listening(&self, shutdown: CancellationToken) {
    self
      .mapper
      .start(self.state.clone(), self.reachability.clone());
    tokio::spawn(
      self
        .reachability
        .clone()
        .follow(shutdown)
        .instrument(info_span!("reachability")),
    );
  }

  /// We logged in: the router is asked to forward our peer port, and whether other users can
  /// connect to us is judged anew.
  pub fn logged_in(&self) {
    self.mapper.logged_in(true);
    self.reachability.logged_in();
  }

  /// The session ended: the port mapping is no longer wanted, and nothing is known of who can
  /// connect to us until the next login.
  pub fn logged_out(&self) {
    self.mapper.logged_in(false);
    self.reachability.logged_out();
  }

  /// The listener's options may have changed: the client's own, which a listener that could
  /// not move keeps as they were, are mapped on the router when `mapping` is on, and a new
  /// port starts the judgment of who can reach us over.
  pub fn listening_changed(&self, mapping: bool) {
    let config = self.client.config();
    let (ip, port) = (config.listen_address(), config.listen_port());
    self.mapper.options(mapping, ip, port);
    self.reachability.listening_on(ip);
    if self.state.current().server.listen.port != port {
      self.state.update(|state| state.server.listen.port = port);
      self.reachability.start_over("the listening port changed");
    }
  }

  /// Connects and keeps reconnecting: starts the watchdog, or, when it was trying already,
  /// starts it over at once instead of waiting out its back-off.
  pub fn connect(&self) -> Connected {
    if self.watchdog.restart() {
      Connected::Restarted
    } else {
      Connected::Started
    }
  }

  /// Disconnects with `reason` and stops reconnecting until asked to connect again. The client
  /// is told even when it reads disconnected, so a connect the watchdog started a moment before
  /// is canceled before it begins a session.
  pub async fn disconnect(&self, reason: Option<String>) {
    self.watchdog.hold();
    let message = reason.unwrap_or_else(|| Intent::User.to_string());
    self.intend(Intent::User);
    self.client.disconnect_because(&message).await;
  }

  /// Ends the server session and connects again at once with the options in effect now, unless
  /// the watchdog is held, as after a disconnect asked for, which it stays; whether it reconnects.
  pub async fn log_in_again(&self) -> bool {
    if !self.watchdog.pause() {
      return false;
    }
    self.intend(Intent::Relogin);
    self
      .client
      .disconnect_because(&Intent::Relogin.to_string())
      .await;
    self.watchdog.resume()
  }

  /// Stops for good at shutdown: the watchdog is canceled, the port mapping removed, the
  /// client disconnected and disposed, and the events this raised are handled before this
  /// returns.
  pub async fn stop(&self) {
    self.watchdog.hold();
    self.mapper.stop().await;
    self.intend(Intent::Shutdown);
    self.client.disconnect_because(SHUTTING_DOWN).await;
    self.client.shutdown().await;
    self.drained.cancel();
    let following = lock(&self.following).take();
    if let Some(task) = following
      && let Err(e) = task.await
    {
      warn!(error = %e, "the client's events were not all handled");
    }
    info!("Client stopped");
  }

  /// Fetches our statistics and privileges from the server into `State.user`: always with
  /// `force`, else only when they were last fetched 4 hours ago or more. Nothing while not
  /// logged in.
  pub async fn refresh_user_statistics(&self, force: bool) -> Result<(), ClientError> {
    let mut fetched = self.statistics.lock().await;
    if !force && fetched.is_some_and(|at| at.elapsed() < STATISTICS_FOR) {
      return Ok(());
    }
    let Some(username) = self.client.username() else {
      return Ok(());
    };
    let statistics = self.client.users().statistics(&username).await?;
    let privileges = self.client.account().privileges().await?;
    let stats = statistics.stats;
    // the server counts the seconds in 32 bits
    let seconds = u32::try_from(privileges.as_secs()).unwrap_or(u32::MAX);
    self.state.update(|state| {
      let user = &mut state.user;
      user.statistics = UserStatistics {
        upload_speed: stats.average_speed,
        directory_count: stats.directory_count,
        file_count: stats.file_count,
        upload_count: stats.upload_count.into(),
      };
      user.privileges.is_privileged = seconds > 0;
      user.privileges.remaining_seconds = seconds;
      user.privileges.expires_at =
        (seconds > 0).then(|| Utc::now() + chrono::Duration::seconds(seconds.into()));
    });
    *fetched = Some(Instant::now());
    debug!(username, "own statistics refreshed");
    Ok(())
  }

  /// Tells the server whether other users may add us to their private rooms. `accept` is read
  /// once the tells before this one have their answers, so each carries the value in effect as
  /// it is sent and the last one sent is the value set last.
  pub async fn tell_invitations(&self, accept: impl FnOnce() -> bool) {
    let _turn = self.invitations.lock().await;
    let accept = accept();
    match self.client.rooms().accept_invitations(accept).await {
      Ok(confirmed) => debug!(accept, confirmed, "private room invitations set"),
      Err(e) => warn!(error = %e, accept, "private room invitations not set"),
    }
  }

  /// Keeps `intent` as why the daemon ends the client's current session, read before it asks.
  fn intend(&self, intent: Intent) {
    let session = self.client.session().number;
    lock(&self.intents).insert(session, intent);
  }

  /// Why the daemon asked for the end of `session`, taken so it is told once; the reasons kept
  /// for earlier sessions, whose ends came before, go with it.
  pub fn take_intent(&self, session: u64) -> Option<Intent> {
    let mut intents = lock(&self.intents);
    let intent = intents.remove(&session);
    intents.retain(|number, _| *number > session);
    intent
  }

  /// Takes the phrases the server asks our search responses to leave out.
  pub fn exclude(&self, phrases: Vec<String>) {
    *lock(&self.excluded) = phrases.into();
  }

  /// The configuration the client's options were last patched from.
  pub fn applied(&self) -> Arc<Loaded<Options>> {
    lock(&self.applied).clone()
  }

  /// Records that the client's options were patched from `options`.
  pub fn set_applied(&self, options: Arc<Loaded<Options>>) {
    *lock(&self.applied) = options;
  }

  /// Clears `State.pendingReconnect`: the session an option change waited for has ended, and
  /// the next one starts with the options in effect.
  pub fn forget_reconnect(&self) {
    self.state.update(|state| state.pending_reconnect = false);
  }
}
