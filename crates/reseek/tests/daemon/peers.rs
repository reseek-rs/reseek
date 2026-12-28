//! The answers to peers against the in-memory daemon: what a blocked user gets at every edge, a
//! name that climbs out of the share, a file sent unasked, our user info, a browse streamed from
//! the cache and written when missing or behind, a folder, and the searches we answer.

use std::path::Path;
use std::time::{Duration, Instant};

use api_types::users::blocking::BlockScope;
use reseek::logging::LogBuffer;
use reseek::testing::{
  SCAN, TRUSTED, TestApp, app, captured_logs, load_agent_host, request, sent_jobs,
};
use reseek_config::NOT_SHARED;
use reseek_downloads::NotTaken;
use reseek_peers::testing::{hold_rewrite, matched, rewriting_views};
use reseek_peers::{
  Answers, browse, directory_contents, enqueue_download, place_in_queue, receive_offer, search,
  user_info,
};
use reseek_shares::View;
use reseek_uploads::NotQueued;
use serde_json::json;
use soulseek_client::Handler;
use soulseek_client::handler::{BrowseReply, Peer};
use soulseek_client::soulseek_proto::{PeerMessage, RemoteFilename, SearchQuery};
use tokio::io::AsyncReadExt;

use crate::support::{edges, exposed, from};

const CONFIG: &str = "[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
                      [transfers.groups.blacklisted]\ncidrs = [\"192.0.2.0/24\"]\n";

fn name(text: &str) -> RemoteFilename {
  RemoteFilename::from(text)
}

fn refused(result: Result<(), NotQueued>) -> bool {
  matches!(result, Err(NotQueued::Refused(reason)) if reason == NOT_SHARED)
}

fn empty_share(reply: BrowseReply) -> bool {
  matches!(reply, BrowseReply::Response(r) if r.directories.is_empty())
}

#[tokio::test]
async fn a_blocked_user_gets_what_a_blocked_user_gets_at_every_edge() {
  let app = app(CONFIG, &[]).await;
  let block = json!({ "scopes": ["uploads", "searches", "browse"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
    .await;
  assert_eq!(answer.status, 200);
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  let file = name("@@music\\a.mp3");

  assert!(refused(
    enqueue_download(&edges, "mallory", peer, &file).await
  ));
  assert!(empty_share(browse(&edges, "mallory", peer).await));
  let folder = directory_contents(&edges, "mallory", peer, &name("@@music\\album")).await;
  let folder = folder.expect("a blocked user is answered");
  assert_eq!(folder.len(), 1);
  assert_eq!(folder[0].name.as_str(), "@@music\\album");
  assert!(folder[0].files.is_empty());
  let info = user_info(&edges, "mallory", peer).await;
  assert_eq!(info.description, "A reseek user.");
  assert_eq!(
    (
      info.upload_slots,
      info.queue_length,
      info.has_free_upload_slot
    ),
    (0, i32::MAX as u32, false)
  );
  assert_eq!(place_in_queue(&edges, "mallory", peer, &file).await, None);

  // an address the configuration blocks is blocked whoever connects from it
  let blocked_network = from("192.0.2.9");
  assert!(empty_share(browse(&edges, "alice", blocked_network).await));
  assert_eq!(
    directory_contents(&edges, "alice", blocked_network, &name("@@music"))
      .await
      .map(|d| d.len()),
    Some(1)
  );
  assert_eq!(
    user_info(&edges, "alice", blocked_network)
      .await
      .queue_length,
    i32::MAX as u32
  );
}

#[tokio::test]
async fn a_user_blocked_from_the_distributed_network_is_refused_as_a_child() {
  let app = app(CONFIG, &[]).await;
  let block = json!({ "scopes": ["distributed"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
    .await;
  assert_eq!(answer.status, 200);
  let answers = Answers::new(edges(&app));
  let peer = |username: &str, ip: &str| Peer {
    username: username.into(),
    address: from(ip),
    confirmed: true,
  };

  assert!(!answers.accept_child(&peer("mallory", "198.51.100.7")));
  assert!(answers.accept_child(&peer("alice", "198.51.100.8")));
  assert!(!answers.accept_child(&peer("alice", "192.0.2.9")));
}

#[tokio::test]
async fn a_file_sent_unasked_is_refused_for_a_name_of_no_file_or_a_blocked_sender() {
  let config = format!("{CONFIG}[transfers.download.received]\nfrom = [\"default\"]\n");
  let app = app(&config, &[]).await;
  let block = json!({ "scopes": ["downloads"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
    .await;
  assert_eq!(answer.status, 200);
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  let rejected = |result| matches!(result, Err(NotTaken::Refused(_)));
  for no_file in ["", "\\", "@@s\\folder\\", " ", "\t"] {
    let offered = receive_offer(&edges, "alice", peer, &name(no_file), 3).await;
    assert!(rejected(offered), "{no_file:?}");
  }
  let file = name("@@s\\a.flac");
  assert!(rejected(
    receive_offer(&edges, "mallory", peer, &file, 3).await
  ));
  assert!(
    rejected(receive_offer(&edges, " ", peer, &file, 3).await),
    "a sender named with whitespace alone"
  );
  assert_eq!(sent_jobs(&app).await, 0, "a refused offer makes no job");
  assert!(
    receive_offer(&edges, "alice", peer, &file, 3).await.is_ok(),
    "the same file from someone else is taken"
  );
  assert_eq!(sent_jobs(&app).await, 1);
}

#[tokio::test]
async fn an_address_blocked_with_a_user_is_refused_with_the_reason_for_blocked_users() {
  let app = app(
    &format!("{CONFIG}[transfers.groups.blacklisted.answers]\nrefusal_reason = \"Banned\"\n"),
    &[],
  )
  .await;
  let block = json!({ "scopes": ["uploads"], "addresses": ["198.51.100.0/24"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
    .await;
  assert_eq!(answer.status, 200, "{:?}", answer.body);
  assert_eq!(answer.json()["addresses"], json!(["198.51.100.0/24"]));
  let edges = edges(&app);
  let file = name("@@music\\a.mp3");
  let banned = |result| matches!(result, Err(NotQueued::Refused(reason)) if reason == "Banned");
  assert!(banned(
    enqueue_download(&edges, "eve", from("198.51.100.9"), &file).await
  ));
  assert!(!banned(
    enqueue_download(&edges, "eve", from("203.0.113.9"), &file).await
  ));
  let bad = json!({ "addresses": ["mallory's house"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(bad)))
    .await;
  assert_eq!(answer.status, 400);
}

#[tokio::test]
async fn a_name_that_climbs_out_of_the_share_is_refused() {
  let app = app(CONFIG, &[]).await;
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  for traversing in ["@@music\\..\\secret.txt", "@@music/./a.mp3", ".."] {
    assert!(
      refused(enqueue_download(&edges, "alice", peer, &name(traversing)).await),
      "{traversing}"
    );
    assert_eq!(
      directory_contents(&edges, "alice", peer, &name(traversing)).await,
      Some(Vec::new()),
      "{traversing}"
    );
  }
}

#[tokio::test]
async fn user_info_carries_the_upload_forecast() {
  let app = app(
    "[transfers.upload]\nslots = 4\n[transfers.groups.default.upload]\nslots = 3\n",
    &[],
  )
  .await;
  let info = user_info(&edges(&app), "alice", from("198.51.100.7")).await;
  assert_eq!(info.description, "A reseek user.");
  assert_eq!(
    (
      info.upload_slots,
      info.queue_length,
      info.has_free_upload_slot
    ),
    (3, 0, true),
    "the group's own slots, all free, with no one waiting"
  );
}

#[tokio::test]
async fn user_info_says_who_may_send_us_files() {
  let friends = "[transfers.groups.user_defined.friends.upload]\n";
  for (groups, permitted) in [
    ("[]", 0),
    ("[\"frends\"]", 0),
    ("[\"default\"]", 1),
    ("[\"buddies\", \"default\"]", 1),
    ("[\"buddies\"]", 2),
    ("[\"buddies\", \"frends\"]", 2),
    ("[\"friends\"]", 3),
    ("[\"buddies\", \"privileged\"]", 3),
  ] {
    let config = format!("{CONFIG}{friends}[transfers.download.received]\nfrom = {groups}\n");
    let edges = edges(&app(&config, &[]).await);
    let asked = user_info(&edges, "alice", from("198.51.100.7")).await;
    assert_eq!(asked.upload_permitted, Some(permitted), "from = {groups}");
    let blocked = user_info(&edges, "alice", from("192.0.2.9")).await;
    assert_eq!(
      blocked.upload_permitted,
      Some(permitted),
      "blocked, from = {groups}"
    );
  }
}

/// A daemon sharing one album from `dir`, with `mallory` blocked by name.
async fn sharing_an_album(dir: &Path) -> TestApp {
  let album = dir.join("Music").join("Album");
  std::fs::create_dir_all(album.join("Disc 2")).unwrap();
  std::fs::write(album.join("01.mp3"), "one").unwrap();
  std::fs::write(album.join("Disc 2").join("02.mp3"), "two").unwrap();
  let config = format!(
    "[shares]\ndirectories = [\"{}\"]\n\
     [transfers.groups.blacklisted]\nmembers = [\"mallory\"]\n",
    dir.join("Music").display()
  );
  app(&config, &[SCAN]).await
}

async fn bytes(reply: BrowseReply) -> Vec<u8> {
  let BrowseReply::Encoded(mut frame) = reply else {
    panic!("not streamed from the cache: {reply:?}");
  };
  let mut bytes = Vec::new();
  frame.reader.read_to_end(&mut bytes).await.unwrap();
  assert_eq!(bytes.len() as u64, frame.len);
  bytes
}

#[tokio::test]
async fn a_browse_streams_the_cache_and_writes_a_missing_one() {
  let dir = tempfile::tempdir().unwrap();
  let app = sharing_an_album(dir.path()).await;
  let edges = edges(&app);
  let cache = app.state.shares.browse_cache(&View::everything());
  let peer = from("198.51.100.7");
  assert_eq!(
    bytes(browse(&edges, "alice", peer).await).await,
    std::fs::read(&cache).unwrap(),
    "the cache as it is"
  );

  std::fs::remove_file(&cache).unwrap();
  let (logs, _capturing) = captured_logs();
  let sent = bytes(browse(&edges, "alice", peer).await).await;
  assert!(warned_missing(&logs), "{:?}", logs.snapshot());
  assert_eq!(sent, std::fs::read(&cache).unwrap(), "written again");
  let PeerMessage::BrowseResponse(listing) = PeerMessage::decode(&sent).unwrap() else {
    panic!("not a browse response");
  };
  let names: Vec<&str> = listing
    .directories
    .iter()
    .map(|d| d.name.as_str())
    .collect();
  assert_eq!(names, ["Music", "Music\\Album", "Music\\Album\\Disc 2"]);

  let empty = browse(&edges, "mallory", peer).await;
  assert!(matches!(empty, BrowseReply::Response(r) if r.directories.is_empty()));
  let metrics = &app.state.telemetry.metrics().browse;
  assert_eq!(metrics.requests_received.get(), 3.0);
  assert_eq!(
    metrics.responses_sent.get(),
    2.0,
    "a blocked user's empty share is not counted"
  );
  assert!(exposed(&app).contains("\nreseek_browse_response_latency_count 2\n"));
}

/// The directory names of a browse response.
fn directories(sent: &[u8]) -> Vec<String> {
  let PeerMessage::BrowseResponse(listing) = PeerMessage::decode(sent).unwrap() else {
    panic!("not a browse response");
  };
  listing
    .directories
    .iter()
    .map(|d| d.name.as_str().to_string())
    .collect()
}

/// Whether `logs` hold a warning that a browse cache was missing.
fn warned_missing(logs: &LogBuffer) -> bool {
  logs.snapshot().iter().any(|record| {
    record.level == api_types::logs::LogLevel::Warning
      && record.message.contains("Browse response not cached")
  })
}

#[tokio::test]
async fn a_browse_right_after_an_agent_loads_lists_its_files_writing_only_its_own_view() {
  let dir = tempfile::tempdir().unwrap();
  for share in ["Music", "Private"] {
    std::fs::create_dir_all(dir.path().join(share).join("Album")).unwrap();
    std::fs::write(dir.path().join(share).join("Album/01.mp3"), "one").unwrap();
  }
  let config = format!(
    "[shares]\ndirectories = [\"{}\", \"{}\"]\n[shares.visible_to]\nPrivate = [\"friends\"]\n",
    dir.path().join("Music").display(),
    dir.path().join("Private").display()
  );
  let app = app(&config, &[SCAN]).await;
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  let (logs, _capturing) = captured_logs();
  let before = directories(&bytes(browse(&edges, "alice", peer).await).await);
  assert!(
    !before.iter().any(|d| d.starts_with("Private")),
    "{before:?}"
  );
  assert!(
    !warned_missing(&logs),
    "a view's first browse writes its cache as a matter of course"
  );

  load_agent_host(&app.state.shares, "nas", "Agent").await;
  let after = directories(&bytes(browse(&edges, "alice", peer).await).await);
  assert!(after.contains(&"Agent".to_string()), "{after:?}");
  let everything = app.state.shares.browse_cache(&View::everything());
  let unbrowsed = directories(&std::fs::read(&everything).unwrap());
  assert!(
    !unbrowsed.contains(&"Agent".to_string()),
    "the view nobody browsed is left to the rewrite after the agents settle: {unbrowsed:?}"
  );
  assert!(!warned_missing(&logs));
}

/// Whether `future`, polled once, is still waiting.
fn pending<F: Future>(future: std::pin::Pin<&mut F>) -> bool {
  let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
  future.poll(&mut cx).is_pending()
}

#[tokio::test]
async fn a_browse_never_waits_for_another_views_cache_being_written() {
  let dir = tempfile::tempdir().unwrap();
  let app = sharing_an_album(dir.path()).await;
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  load_agent_host(&app.state.shares, "nas", "Agent").await;
  let hiding = View::of(
    &reseek_shares::options::Shares {
      visible_to: [("Music".to_string(), vec!["family".to_string()])].into(),
      ..Default::default()
    },
    &std::collections::BTreeSet::new(),
  );
  assert_ne!(hiding, View::everything());
  assert_eq!(
    app.state.shares.current_browse_cache(&View::everything()),
    None,
    "alice's cache is behind the agent"
  );
  // another view's browse is writing its cache
  let writing = hold_rewrite(&edges, &hiding).await;
  let browsed = tokio::time::timeout(Duration::from_secs(10), browse(&edges, "alice", peer))
    .await
    .expect("alice's browse waited for another view");
  let listed = directories(&bytes(browsed).await);
  assert!(listed.contains(&"Agent".to_string()), "{listed:?}");
  // a browse of the held view waits, and lets go of it whether it gives up before or after
  // the browse holding the view is done
  let mut first = Box::pin(hold_rewrite(&edges, &hiding));
  assert!(pending(first.as_mut()), "the same view waits");
  drop(first);
  let mut last = Box::pin(hold_rewrite(&edges, &hiding));
  assert!(pending(last.as_mut()));
  drop(writing);
  drop(last);
  assert_eq!(
    rewriting_views(&edges),
    0,
    "a view nobody holds or waits for is forgotten"
  );
}

#[tokio::test]
async fn a_folder_request_gets_the_folder_and_what_is_below_it() {
  let dir = tempfile::tempdir().unwrap();
  let app = sharing_an_album(dir.path()).await;
  let edges = edges(&app);
  let peer = from("198.51.100.7");
  let album = RemoteFilename::from("Music\\Album");
  let folder = directory_contents(&edges, "alice", peer, &album)
    .await
    .unwrap();
  let listed: Vec<(&str, Vec<&str>)> = folder
    .iter()
    .map(|d| {
      (
        d.name.as_str(),
        d.files.iter().map(|f| f.filename.as_str()).collect(),
      )
    })
    .collect();
  assert_eq!(
    listed,
    [
      ("Music\\Album", vec!["01.mp3"]),
      ("Music\\Album\\Disc 2", vec!["02.mp3"])
    ]
  );
  let unknown = RemoteFilename::from("Music\\Elsewhere");
  let folder = directory_contents(&edges, "alice", peer, &unknown)
    .await
    .unwrap();
  assert_eq!(folder.len(), 1);
  assert!(folder[0].files.is_empty());
}

#[tokio::test]
async fn a_buddy_name_on_an_unconfirmed_connection_is_answered_as_everyone() {
  let dir = tempfile::tempdir().unwrap();
  let album = dir.path().join("Music").join("Album");
  std::fs::create_dir_all(&album).unwrap();
  std::fs::write(album.join("01.mp3"), "one").unwrap();
  let config = format!(
    "[shares]\ndirectories = [\"{}\"]\n[shares.visible_to]\nMusic = [\"buddies\"]\n",
    dir.path().join("Music").display()
  );
  let app = app(&config, &[SCAN]).await;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let edges = edges(&app);
  // logged out, the server tells nothing of alice, so a connection in her name proves nothing
  let peer = from("198.51.100.7");
  let PeerMessage::BrowseResponse(listing) =
    PeerMessage::decode(&bytes(browse(&edges, "alice", peer).await).await).unwrap()
  else {
    panic!("not a browse response");
  };
  assert!(listing.directories.is_empty(), "{:?}", listing.directories);
  let album = RemoteFilename::from("Music\\Album");
  let folder = directory_contents(&edges, "alice", peer, &album)
    .await
    .unwrap();
  assert!(folder.iter().all(|d| d.files.is_empty()), "{folder:?}");
  let file = RemoteFilename::from("Music\\Album\\01.mp3");
  let queued = enqueue_download(&edges, "alice", peer, &file).await;
  assert!(
    matches!(&queued, Err(NotQueued::Refused(r)) if r == NOT_SHARED),
    "{queued:?}"
  );
}

/// A daemon sharing one album from `dir`, with the request filters `filters`, one worker
/// and the fewest waiting requests the options allow.
async fn sharing_abbey_road(dir: &Path, filters: &str) -> TestApp {
  let album = dir.join("Music").join("Abbey Road");
  std::fs::create_dir_all(&album).unwrap();
  std::fs::write(album.join("01 - Come Together.mp3"), "one").unwrap();
  std::fs::write(album.join("02 - Something.mp3"), "two").unwrap();
  let config = format!(
    "remote_configuration = true\n\
     [shares]\ndirectories = [\"{}\"]\n\
     [filters.search]\nrequest = [{filters}]\n\
     [throttling.search.incoming]\nconcurrency = 1\ncircuit_breaker = 100\n\
     [web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n\
     [transfers.groups.blacklisted]\ncidrs = [\"192.0.2.0/24\"]\n",
    dir.join("Music").display()
  );
  app(&config, &[SCAN]).await
}

/// The value of the metric line that starts with `name `.
fn metric(app: &TestApp, name: &str) -> f64 {
  let text = exposed(app);
  let line = text
    .lines()
    .find(|line| line.starts_with(&format!("{name} ")))
    .unwrap_or_else(|| panic!("no {name} in {text}"));
  line.rsplit(' ').next().unwrap().parse().unwrap()
}

#[tokio::test]
async fn a_search_finds_what_nothing_turns_away() {
  let dir = tempfile::tempdir().unwrap();
  let app = sharing_abbey_road(dir.path(), "\"^something$\"").await;
  let edges = edges(&app);
  assert_eq!(
    matched(&edges, "alice", "abbey -something").await.unwrap(),
    ["Music\\Abbey Road\\01 - Come Together.mp3"]
  );
  assert_eq!(
    matched(&edges, "alice", "help").await,
    None,
    "nothing matches"
  );
  assert_eq!(
    matched(&edges, "alice", "-abbey").await,
    None,
    "only exclusions"
  );
  assert_eq!(
    matched(&edges, "alice", "SOMETHING").await,
    None,
    "a filter ignores case"
  );
  assert_eq!(
    metric(&app, "reseek_search_incoming_filter_latency_count"),
    2.0
  );
  assert_eq!(
    metric(&app, "reseek_search_incoming_query_latency_count"),
    2.0
  );

  // the server's excluded phrases leave out what they cover
  app
    .state
    .network
    .exclude(vec!["come together".into(), "something".into()]);
  assert_eq!(matched(&edges, "alice", "abbey").await, None);
  app.state.network.exclude(Vec::new());

  // a user known to be blocked is turned away before anything is looked up
  let block = json!({ "scopes": ["searches"] });
  let answer = app
    .send(request("PUT", "/api/v0/users/mallory/block", Some(block)))
    .await;
  assert_eq!(answer.status, 200);
  assert!(matched(&edges, "mallory", "abbey").await.is_some());
  assert!(
    app
      .state
      .users
      .is_blocked("mallory", None, BlockScope::Searches)
  );
  assert_eq!(matched(&edges, "mallory", "abbey").await, None);
}

#[tokio::test]
async fn our_own_search_is_taken_only_while_a_search_of_ours_asks_us() {
  use reseek::testing::soulseek::{self, Server, US};
  use soulseek_client::soulseek_proto::ServerRequest;

  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  let edges = edges(&app);
  let query = SearchQuery::parse("abbey");
  // whether a search of `username`'s with `token` is taken, which counts it
  let taken = async |username: &str, token: u32| {
    let received = || metric(&app, "reseek_search_incoming_requests_received");
    let before = received();
    search(&edges, username, token, &query).await;
    received() > before
  };
  assert!(taken("alice", 7).await, "another user's search");
  assert!(!taken(US, 7).await, "ours, which asked no one");
  let others = app.state.network.user_search(7, vec!["bob".into()]);
  assert!(!taken(US, 7).await, "ours, which asked others");
  drop(others);
  let ours = app
    .state
    .network
    .user_search(7, vec!["bob".into(), US.into()]);
  assert!(taken(US, 7).await, "ours, which asked us");
  assert!(!taken(US, 8).await, "another of ours");
  drop(ours);
  assert!(!taken(US, 7).await, "once it ended");

  // a search of users started through the API is known while it runs
  let body = json!({
    "searchText": "pink floyd",
    "searchTimeout": 60_000,
    "scope": { "type": "user", "subjects": [US] }
  });
  let started = app
    .send(request("POST", "/api/v0/searches", Some(body)))
    .await;
  assert_eq!(started.status, 200, "{:?}", started.body);
  let token = server
    .received(|request| match request {
      ServerRequest::UserSearch(search) => Some(search.token),
      _ => None,
    })
    .await;
  assert!(taken(US, token).await);
}

#[tokio::test]
async fn a_live_filter_change_still_ignores_case() {
  let dir = tempfile::tempdir().unwrap();
  let app = sharing_abbey_road(dir.path(), "").await;
  let edges = edges(&app);
  assert!(matched(&edges, "alice", "abbey").await.is_some());
  let change = json!({ "set": { "filters.search.request": ["^ABBEY$"] } });
  let answer = app
    .send(request("PATCH", "/api/v0/options", Some(change)))
    .await;
  assert_eq!(answer.status, 200, "{:?}", answer.body);
  let deadline = Instant::now() + Duration::from_secs(10);
  while matched(&edges, "alice", "ABBEY").await.is_some() {
    assert!(Instant::now() < deadline, "the filters never changed");
    tokio::time::sleep(Duration::from_millis(20)).await;
  }
  assert_eq!(matched(&edges, "alice", "abbey").await, None);
}

#[tokio::test]
async fn a_buddy_name_whose_answer_could_reach_someone_else_is_answered_as_everyone() {
  let dir = tempfile::tempdir().unwrap();
  let album = dir.path().join("Music").join("Abbey Road");
  std::fs::create_dir_all(&album).unwrap();
  std::fs::write(album.join("01 - Come Together.mp3"), "one").unwrap();
  let config = format!(
    "[shares]\ndirectories = [\"{}\"]\n[shares.visible_to]\nMusic = [\"buddies\"]\n",
    dir.path().join("Music").display()
  );
  let app = app(&config, &[SCAN]).await;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let edges = edges(&app);
  // logged out, the server tells nothing of alice, so where an answer would go is unknown
  assert_eq!(matched(&edges, "alice", "abbey").await, None);
}
