//! How we answer what other users ask of us, and what we tell them about ourselves: an upload
//! queued, our share listing, a folder's contents, a search, our user info, a file's place in
//! our upload queue and a file they send unasked. Each answer passes the checks at the network's
//! edge first: a name with a `.` or `..` part is refused, and a user blocked from what they ask
//! for gets what a blocked user gets. Listings, folders and searches are answered from what we
//! share; uploads, places in the upload queue and the queue figures from the upload engine;
//! files sent unasked by the download engine; our text and picture from the options. Over those go
//! the answers the asking user's groups set: a text, a picture, made-up figures and a reason for a
//! refusal.

#![warn(missing_docs)]

mod browse;
#[cfg(test)]
mod harness;
pub mod profile;
mod search;
pub mod template;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod told;

use soulseek_client::soulseek_proto;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock, Weak};

use api_types::activity::ActivityKind;
use api_types::users::blocking::BlockScope;
use cascade::Watcher;
use reseek_shares::LogLimiter;
use reseek_shares::traverses;
use soulseek_client::Client;
use soulseek_client::handler::{
  self, BrowseReply, Handler, OfferReply, Peer, SearchReply, UploadReply,
};
use soulseek_proto::peer::{Directory, UserInfo};
use soulseek_proto::{RemoteFilename, SearchQuery};
use tracing::{debug, info, warn};

pub use browse::{browse, directory_contents};
pub use search::{IncomingSearches, dropped_by_client, search};

use reseek_config::{DEFAULT_GROUP, NOT_SHARED, Options};
use reseek_core::activity::Activity;
use reseek_core::error::ServiceError;
use reseek_core::state::StateOwner;
use reseek_downloads::{Downloads, NotTaken};
use reseek_network::Network;
use reseek_shares::Shares;
use reseek_telemetry::Telemetry;
pub use reseek_uploads::OVERWHELMED;
use reseek_uploads::{ENQUEUE_FAILED, NotQueued, QUEUE_FULL, Uploads};
use reseek_users::{Directory as Users, Placement, StandIn, upload_permitted};
use told::{Asked, Told};

/// Requests with a `.` or `..` part, which a peer could send at any rate.
static TRAVERSING: LogLimiter = LogLimiter::new();
/// Requests from blocked users, likewise.
static BLOCKED: LogLimiter = LogLimiter::new();

/// What the answers are made from.
pub struct Edges {
  /// who is blocked from what
  users: Arc<Users>,
  /// where what other users ask of us is noted
  activity: Arc<Activity>,
  /// what we share
  shares: Arc<Shares>,
  /// the options, read once per request
  config: Watcher<Options>,
  /// the metrics the answers are counted in
  telemetry: Arc<Telemetry>,
  /// the state document, for our own figures
  state: StateOwner,
  /// the network the answers go out on, for the requester's address and our own figures,
  /// attached once while the daemon is built; it holds the client, which holds the answers
  network: OnceLock<Weak<Network>>,
  /// the workers, the waiting count and the request filters of other users' searches
  searches: IncomingSearches,
  /// the browse caches being written on a browse, one lock per view, so browses of a view
  /// that find its cache missing or behind write it once and other views' browses never wait
  rebuilding: browse::Rewrites,
  /// the upload engine, attached once while the daemon is built
  uploads: OnceLock<Arc<Uploads>>,
  /// the download engine, attached with the upload engine
  downloads: OnceLock<Arc<Downloads>>,
}

impl Edges {
  /// The answers from `users`, `shares` and `config`, counted in `telemetry`, with our own
  /// figures from `state` and `searches` working out the searches. They go out on the network
  /// attached later.
  pub fn new(
    users: Arc<Users>,
    activity: Arc<Activity>,
    shares: Arc<Shares>,
    config: Watcher<Options>,
    telemetry: Arc<Telemetry>,
    state: StateOwner,
    searches: IncomingSearches,
  ) -> Self {
    Self {
      users,
      activity,
      shares,
      config,
      telemetry,
      state,
      network: OnceLock::new(),
      searches,
      rebuilding: browse::Rewrites::default(),
      uploads: OnceLock::new(),
      downloads: OnceLock::new(),
    }
  }

  /// Sends the answers out on `network`, and answers upload requests, places in the queue and
  /// the queue figures with `uploads`, and files sent unasked with `downloads`, from now on;
  /// done once, while the daemon is built, before anything connects.
  pub fn attach(&self, network: &Arc<Network>, uploads: Arc<Uploads>, downloads: Arc<Downloads>) {
    assert!(
      self.network.set(Arc::downgrade(network)).is_ok()
        && self.uploads.set(uploads).is_ok()
        && self.downloads.set(downloads).is_ok(),
      "the network and the transfer engines are attached once"
    );
  }

  /// The workers, the waiting count and the request filters of other users' searches.
  pub fn searches(&self) -> &IncomingSearches {
    &self.searches
  }

  /// The network the answers go out on, `None` once the daemon stops.
  fn network(&self) -> Option<Arc<Network>> {
    self
      .network
      .get()
      .expect("the network is attached while the daemon is built, before peers reach it")
      .upgrade()
  }

  /// Whether a search in `username`'s name is one in our own name that we did not send to
  /// ourselves: our own searches come back through the server and the distributed parent, and
  /// only one we sent to users we are among is answered.
  fn own_unasked(&self, username: &str, token: u32) -> bool {
    // the network goes only when the daemon stops
    let Some(network) = self.network() else {
      return false;
    };
    network.client().username().as_deref() == Some(username)
      && !network.own_search_asks(token, username)
  }

  fn uploads(&self) -> &Uploads {
    self
      .uploads
      .get()
      .expect("the upload engine is attached while the daemon is built, before peers reach it")
  }
}

/// How the client answers peers: from the answers at the network's edge. A peer's `confirmed`
/// is not read: whether a request counts as its user's is decided by `Directory::confirms`
/// and `Directory::is_at`, which ask the server for the address at the time. Every relayed request
/// is dialed, the parent nearest the top of its branch is taken, as the client does by default, and
/// a child is let in while a slot is free unless they are blocked from the distributed network.
pub struct Answers(Arc<Edges>);

impl Answers {
  /// The answers made from `edges`.
  pub fn new(edges: Arc<Edges>) -> Self {
    Self(edges)
  }
}

impl Handler for Answers {
  async fn search(&self, _: &Client, search: &handler::SearchRequest) -> Option<SearchReply> {
    let query = SearchQuery::parse(&search.query);
    self::search(&self.0, &search.username, search.token, &query).await
  }

  async fn browse(&self, _: &Client, peer: &Peer) -> Option<BrowseReply> {
    Some(self::browse(&self.0, &peer.username, peer.address).await)
  }

  async fn folder(
    &self,
    _: &Client,
    peer: &Peer,
    directory: &RemoteFilename,
  ) -> Option<Vec<Directory>> {
    directory_contents(&self.0, &peer.username, peer.address, directory).await
  }

  async fn user_info(&self, _: &Client, peer: &Peer) -> Option<UserInfo> {
    Some(self::user_info(&self.0, &peer.username, peer.address).await)
  }

  async fn upload(&self, _: &Client, peer: &Peer, request: &handler::UploadRequest) -> UploadReply {
    let queued = enqueue_download(&self.0, &peer.username, peer.address, &request.filename).await;
    decision(queued, &request.filename)
  }

  async fn place_in_queue(
    &self,
    _: &Client,
    peer: &Peer,
    filename: &RemoteFilename,
  ) -> Option<u32> {
    self::place_in_queue(&self.0, &peer.username, peer.address, filename).await
  }

  async fn unasked_offer(
    &self,
    _: &Client,
    peer: &Peer,
    filename: &RemoteFilename,
    size: u64,
  ) -> OfferReply {
    match receive_offer(&self.0, &peer.username, peer.address, filename, size).await {
      Ok(()) => OfferReply::Taken,
      Err(not_taken) => refused(&not_taken),
    }
  }

  fn accept_child(&self, peer: &Peer) -> bool {
    !blocked(
      &self.0,
      &peer.username,
      Some(peer.address),
      BlockScope::Distributed,
    )
  }
}

/// What the sender of a file offered unasked is told when it is refused, whatever the reason.
const NOT_TAKEN: &str = "Cancelled";

/// The answer a file offered unasked is refused with: our reason is logged here and the sender
/// is told [`NOT_TAKEN`].
fn refused(not_taken: &NotTaken) -> OfferReply {
  match not_taken {
    NotTaken::Refused(reason) => debug!(reason, "file offered unasked refused"),
    NotTaken::Failed(error) => warn!(error, "file offered unasked not taken"),
  }
  OfferReply::Refused(NOT_TAKEN.into())
}

/// What the peer is told of its request for `filename`, as `queued` went: a failure here is
/// logged and refused with [`ENQUEUE_FAILED`].
fn decision(queued: Result<(), NotQueued>, filename: &RemoteFilename) -> UploadReply {
  match queued {
    Ok(()) => UploadReply::Queue,
    Err(NotQueued::Refused(reason)) => UploadReply::Deny(reason),
    Err(NotQueued::Limited { reason, .. }) => UploadReply::Deny(reason.into()),
    Err(NotQueued::Later) => UploadReply::Later,
    Err(NotQueued::Failed(error)) => {
      warn!(%filename, %error, "upload request resolver failed");
      UploadReply::Deny(ENQUEUE_FAILED.into())
    }
  }
}

/// Logs, at most once a minute with a count, a request with a `.` or `..` part.
fn suspicious(username: &str, what: &str, name: &str) {
  if let Some(suppressed) = TRAVERSING.allow() {
    warn!(
      username,
      what, name, suppressed, "Suspicious request from a user containing unsafe path segments"
    );
  }
}

/// Logs, at most once a minute with a count, a request refused because `username` is blocked
/// from `scope`.
fn log_refused(username: &str, scope: BlockScope) {
  if let Some(suppressed) = BLOCKED.allow() {
    info!(username, %scope, suppressed, "request from a blocked user refused");
  }
}

/// Whether `username` from `endpoint` is blocked from `scope`, logged at most once a minute
/// with a count when they are.
fn blocked(edges: &Edges, username: &str, endpoint: Option<SocketAddr>, scope: BlockScope) -> bool {
  let blocked = edges
    .users
    .is_blocked(username, endpoint.map(|e| e.ip()), scope);
  if blocked {
    log_refused(username, scope);
  }
  blocked
}

/// [`blocked`] from `scope`, asking the server about `username` when nothing known blocks them
/// and a group its word puts users in blocks from `scope`, so a user it is yet to tell of is not
/// let through.
async fn blocked_asking(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  scope: BlockScope,
) -> bool {
  if blocked(edges, username, Some(endpoint), scope) {
    return true;
  }
  if !edges.users.server_decides_block(scope) {
    return false;
  }
  // asked for the questions it puts to the server, whose answers the check reads
  placement(edges, username, endpoint.ip()).await;
  blocked(edges, username, Some(endpoint), scope)
}

/// A peer asks us to queue an upload of `filename`: a name with a `.` or `..` part is refused,
/// a request finding too many waiting to be decided is dropped, one from a new user is refused
/// when the queue holds as many users as it takes, overall or from the peer's address, and a
/// user blocked from uploads is told the reason of their highest group that blocks from uploads
/// and sets one, else `blocking.refusal_reason`; the upload engine decides the rest,
/// and one it refuses for a daily or weekly limit is told the reason their groups set. Every other
/// refusal is told in its own words, which other clients act on.
pub async fn enqueue_download(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  filename: &RemoteFilename,
) -> Result<(), NotQueued> {
  let uploads = edges.uploads();
  uploads.request_received();
  if traverses(filename.as_str()) {
    suspicious(username, "enqueue", filename.as_str());
    uploads.request_refused();
    return Err(NotQueued::Refused(NOT_SHARED.into()));
  }
  if uploads.overwhelmed(username) {
    return Err(NotQueued::Refused(OVERWHELMED.into()));
  }
  if uploads.queue_full(username, endpoint.ip()) {
    return Err(NotQueued::Refused(QUEUE_FULL.into()));
  }
  if blocked_asking(edges, username, endpoint, BlockScope::Uploads).await {
    uploads.request_refused();
    let options = edges.config.current();
    let from = Asked::From(endpoint.ip());
    let placement = edges.users.placement_at(username, endpoint.ip());
    let told = Told::blocked(edges, &options.values, username, from, &placement);
    return Err(NotQueued::Refused(told.refusal_reason(NOT_SHARED).await));
  }
  let sees = edges.users.sees_from(username, endpoint.ip()).await;
  let requested = uploads
    .request(username, endpoint.ip(), filename.as_str(), sees)
    .await;
  if let Err(NotQueued::Limited { reason, placement }) = &requested {
    let options = edges.config.current();
    let from = Asked::From(endpoint.ip());
    let told = Told::placed(edges, &options.values, username, from, placement);
    return Err(NotQueued::Refused(told.refusal_reason(reason).await));
  }
  requested?;
  edges.activity.queued(username, filename.as_str());
  Ok(())
}

/// A peer offers to send us `filename` unasked: a name with a `.` or `..` part and a user blocked
/// from downloads are refused, and the download engine decides the rest. The client logs the
/// refusal.
pub async fn receive_offer(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  filename: &RemoteFilename,
  size: u64,
) -> Result<(), NotTaken> {
  if traverses(filename.as_str()) {
    return Err(NotTaken::Refused("the file name has a . or .. part".into()));
  }
  if edges
    .users
    .is_blocked(username, Some(endpoint.ip()), BlockScope::Downloads)
  {
    return Err(NotTaken::Refused("the sender is blocked".into()));
  }
  edges
    .downloads
    .get()
    .expect("the download engine is attached while the daemon is built, before peers reach it")
    .receive(username, endpoint.ip(), filename.as_str(), size)
    .await
}

/// A peer asks for our user info: our description and picture, who may send us files, and the
/// upload slots, all as their groups are told them, or as blocked users are told them.
pub async fn user_info(edges: &Edges, username: &str, endpoint: SocketAddr) -> UserInfo {
  let options = edges.config.current();
  let (options, from) = (&options.values, endpoint.ip());
  if blocked_asking(edges, username, endpoint, BlockScope::Uploads).await {
    let placement = edges.users.placement_at(username, from);
    let told = Told::blocked(edges, options, username, Asked::From(from), &placement);
    return profile(&told, options).await;
  }
  edges.activity.record(Some(username), ActivityKind::Profile);
  let placement = placement(edges, username, from).await;
  debug!(username, queue = placement.queue, "user info asked for");
  let told = Told::placed(edges, options, username, Asked::From(from), &placement);
  profile(&told, options).await
}

/// Our user info as one user would get it, with where each value comes from.
#[derive(Clone, Debug)]
pub struct Preview {
  /// who would be sent it
  pub username: String,
  /// what they would be sent
  pub info: UserInfo,
  /// the highest group they are in, `default` for a user blocked from uploads
  pub group: String,
  /// they are blocked from uploads, so only their groups that block from uploads count
  pub blocked: bool,
  /// their country, as ISO 3166-1 alpha-2
  pub country: Option<String>,
  /// the group each value comes from
  pub sources: Sources,
}

/// The group each value of our user info comes from, `None` for our profile and the real figures.
/// For a blocked user it is the highest of their groups that blocks from uploads and sets the
/// value, `None` for what blocked users are told when none does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
  /// where the text comes from
  pub description: Option<String>,
  /// where the picture comes from
  pub picture: Option<String>,
  /// where the number of slots comes from
  pub upload_slots: Option<String>,
  /// where it comes from whether a slot is free
  pub free_upload_slot: Option<String>,
  /// where the queue length comes from
  pub queue_length: Option<String>,
}

/// Our user info as `username` themselves would get it if they asked now, from the address known
/// for them. The server is asked about them while logged in, and nothing is noted as asked for.
pub async fn preview(edges: &Edges, username: &str) -> Preview {
  let (placement, at) = match edges.network() {
    Some(network) => {
      edges
        .users
        .placement_previewed(network.client(), username)
        .await
    }
    // the network goes only when the daemon stops
    None => (edges.users.placement(username), None),
  };
  let options = edges.config.current();
  let blocked = edges.users.is_blocked(username, at, BlockScope::Uploads);
  let from = Asked::Preview(at);
  previewed(edges, &options.values, username, from, blocked, &placement).await
}

/// The name of a user made up for a preview while logged out.
const MADE_UP: &str = "user";

/// Our user info as a user in exactly `groups`, or one `blocked` from everything, would get it if
/// they asked now. They are made up: they have our own name while logged in, nothing was sent to
/// them, and the server is asked nothing. Blocked from uploads, by `blocked` or a group, only
/// their groups that block from uploads count.
///
/// # Errors
///
/// A 400 naming the first of `groups` the configuration does not have.
pub async fn preview_in(
  edges: &Edges,
  groups: &[String],
  blocked: bool,
) -> Result<Preview, ServiceError> {
  let options = edges.config.current();
  let made_up = StandIn::new(&options.values, groups, blocked)?;
  let blocked = made_up.is_blocked(BlockScope::Uploads);
  let username = edges
    .network()
    .and_then(|network| network.client().username())
    .unwrap_or_else(|| MADE_UP.to_string());
  let from = Asked::StandIn(&made_up);
  let placement = &made_up.placement;
  Ok(previewed(edges, &options.values, &username, from, blocked, placement).await)
}

/// Our user info as `username`, in the groups of `placement` or `blocked` from uploads, would get
/// it under `options`.
async fn previewed(
  edges: &Edges,
  options: &Options,
  username: &str,
  from: Asked<'_>,
  blocked: bool,
  placement: &Placement,
) -> Preview {
  let (told, group) = if blocked {
    let told = Told::blocked(edges, options, username, from, placement);
    (told, DEFAULT_GROUP)
  } else {
    let told = Told::placed(edges, options, username, from, placement);
    (told, placement.highest())
  };
  Preview {
    username: username.to_string(),
    info: profile(&told, options).await,
    group: group.to_string(),
    blocked,
    country: told.country(),
    sources: told.sources(),
  }
}

/// The groups `username`, asking from `from`, is answered by, or a stranger's when the request
/// does not count as theirs. The server is asked about a user nothing is known of, so one who
/// shares little is known to.
async fn placement(edges: &Edges, username: &str, from: IpAddr) -> Placement {
  match edges.network() {
    Some(network) => {
      edges
        .users
        .placement_from(network.client(), username, from)
        .await
    }
    // the network goes only when the daemon stops
    None => edges.users.placement(username),
  }
}

/// Our user info as `told` to the user asking.
async fn profile(told: &Told<'_>, options: &Options) -> UserInfo {
  let figures = told.figures();
  UserInfo {
    description: told.description(figures).await,
    picture: told.picture().await,
    upload_slots: figures.slots,
    queue_length: figures.queue_length,
    has_free_upload_slot: figures.free_slot,
    upload_permitted: Some(upload_permitted(options)),
  }
}

/// A peer asks for its place in our upload queue: the place their groups are told, or the real
/// one. A blocked user is not answered. Nor is a file the queue does not hold, or a request in a
/// group member's name that is not confirmed as theirs, since the queue holds nothing of a
/// stranger's under their name.
pub async fn place_in_queue(
  edges: &Edges,
  username: &str,
  endpoint: SocketAddr,
  filename: &RemoteFilename,
) -> Option<u32> {
  if blocked(edges, username, Some(endpoint), BlockScope::Uploads) {
    return None;
  }
  let place = edges.uploads().place(username, filename.as_str())?;
  let options = edges.config.current();
  let (options, from) = (&options.values, endpoint.ip());
  let placement = placement(edges, username, from).await;
  if placement.stranger {
    return None;
  }
  let told = Told::placed(edges, options, username, Asked::From(from), &placement);
  Some(told.queue_place(place))
}
