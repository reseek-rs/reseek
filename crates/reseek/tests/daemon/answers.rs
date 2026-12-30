//! What users of different groups are told of this account in place of what everyone is told: the
//! text, the picture and the figures of our user info and of a search's answer, a place in the
//! queue, and the reason a download is refused, asked as members, as a stranger in a member's name
//! and as a blocked user.

use api_types::transfers::{TransferDirection, TransferOutcome, TransferState};
use chrono::Utc;
use reseek::testing::soulseek::Server;
use reseek::testing::{SCAN, TRUSTED, TestApp};
use reseek_config::{LARGEST_FIGURE, NOT_SHARED};
use reseek_peers::{
  browse, directory_contents, enqueue_download, place_in_queue, search, user_info,
};
use reseek_transfer_records::Record;
use reseek_transfer_records::fixtures::{Row, insert};
use reseek_transfer_records::state::State;
use reseek_uploads::NotQueued;
use serde_json::{Value, json};
use soulseek_client::handler::{BrowseReply, Matches, SearchReply};
use soulseek_client::soulseek_proto;
use soulseek_proto::peer::UserInfo;
use soulseek_proto::server::{UserStatistics, UserStats};
use soulseek_proto::{RemoteFilename, SearchQuery, ServerRequest, ServerResponse};
use uuid::Uuid;

use crate::support::{REPORTED, edges, from, reported, reporting};

const SHARED: &str = "Music\\Album\\01.mp3";
/// An address no user is reported at.
const ELSEWHERE: &str = "203.0.113.50";

struct Asked {
  app: TestApp,
  server: Server,
  /// the shared files and the pictures
  _files: tempfile::TempDir,
}

/// [`asked_on`] with [`reporting`]'s server.
async fn asked(groups: &str) -> Asked {
  asked_on(reporting().await, groups).await
}

/// A daemon logged in to `server`, sharing one file, with six slots, a text and a
/// picture of its own, and the groups `groups`: alice is in friends, bob is a buddy and mallory is
/// blocked from uploads.
async fn asked_on(server: Server, groups: &str) -> Asked {
  let files = tempfile::tempdir().unwrap();
  let path = |name: &str| files.path().join(name).display().to_string();
  std::fs::create_dir_all(files.path().join("music/Album")).unwrap();
  std::fs::write(files.path().join("music/Album/01.mp3"), "one").unwrap();
  std::fs::write(files.path().join("ours.jpg"), "ours").unwrap();
  std::fs::write(files.path().join("friends.jpg"), "friends").unwrap();
  let config = format!(
    "{TRUSTED}[shares]\ndirectories = [\"[Music]{}\"]\n\
     [soulseek]\npicture = \"{}\"\n\
     description = \"{{{{user}}}} {{{{group}}}} {{{{slots}}}} {{{{free_slot}}}} \
     {{{{queue_length}}}} {{{{files_sent_to_user}}}}/{{{{files_sent}}}} {{{{shared_files}}}} {{{{nope}}}}\"\n\
     [transfers.upload]\nslots = 6\n{}",
    path("music"),
    path("ours.jpg"),
    groups.replace("FRIENDS_PICTURE", &path("friends.jpg")),
  );
  let app = reseek::testing::soulseek::app_with(&config, &[SCAN]).await;
  server.login(&app).await;
  for (path, body, status) in [
    ("alice/groups", Some(json!({ "groups": ["friends"] })), 204),
    ("bob/buddy", None, 204),
    ("mallory/block", Some(json!({ "scopes": ["uploads"] })), 200),
  ] {
    let (answered, body) = app
      .call("PUT", &format!("/api/v0/users/{path}"), body)
      .await;
    assert_eq!(answered, status, "{path}: {body}");
  }
  Asked {
    app,
    server,
    _files: files,
  }
}

impl Asked {
  async fn info(&self, username: &str, at: &str) -> UserInfo {
    user_info(&edges(&self.app), username, from(at)).await
  }

  async fn found(&self, username: &str) -> Matches {
    let query = SearchQuery::parse("album");
    match search(&edges(&self.app), username, 7, &query).await {
      Some(SearchReply::Matches(matches)) => matches,
      other => panic!("no files offered to {username}: {other:?}"),
    }
  }

  /// What `username` asking for `filename` is told, `None` when it is queued.
  async fn refused(&self, username: &str, filename: &str) -> Option<String> {
    let file = RemoteFilename::from(filename);
    match enqueue_download(&edges(&self.app), username, from(REPORTED), &file).await {
      Ok(()) => None,
      Err(NotQueued::Refused(reason)) => Some(reason),
      Err(other) => panic!("not a refusal the peer is told as it is: {other:?}"),
    }
  }

  async fn place(&self, username: &str, at: &str, filename: &str) -> Option<u32> {
    let file = RemoteFilename::from(filename);
    place_in_queue(&edges(&self.app), username, from(at), &file).await
  }

  /// Counts a file as sent to `username` in what the texts say was sent.
  fn sent_to(&self, username: &str) {
    let mut sent = Record::upload(username, SHARED, 3);
    sent.state = State::Completed(TransferOutcome::Succeeded);
    self.app.state.uploads.sent().completed(&sent);
  }

  /// Puts a file sent to `username` today among those that count against their limits.
  async fn one_today(&self, username: &str) {
    let mut sent = Row::new(
      username,
      TransferDirection::Upload,
      TransferState::Completed(TransferOutcome::Succeeded),
    );
    let now = Utc::now();
    (sent.started_at, sent.ended_at) = (Some(now), Some(now));
    insert(&self.app.state.transfers, vec![sent]).await;
  }

  /// Puts an upload of another file to `username` among those that count against their limits.
  async fn one_queued(&self, username: &str) {
    let queued = Row::new(
      username,
      TransferDirection::Upload,
      TransferState::QueuedLocally,
    );
    insert(&self.app.state.transfers, vec![queued]).await;
  }
}

/// The slots, whether one is free, and the queue length of `info`.
fn figures(info: &UserInfo) -> (u32, bool, u32) {
  (
    info.upload_slots,
    info.has_free_upload_slot,
    info.queue_length,
  )
}

#[tokio::test]
async fn each_asker_is_told_what_their_groups_set_and_the_same_figures_in_a_search() {
  let asked = asked(
    "[transfers]\ngroup_order = [\"friends\", \"buddies\", \"leechers\"]\n\
     [transfers.groups.friends.answers]\n\
     description = \"hi {{user}} of {{group}}: {{slots}} {{free_slot}} {{queue_length}}\"\n\
     picture = \"FRIENDS_PICTURE\"\nupload_slots = 40\nqueue_length = 12\nfree_slot = \"no\"\n\
     upload_speed = 3\n\
     [transfers.groups.buddies.answers]\ndescription = \"\"\npicture = \"\"\nqueue_length = 5\n",
  )
  .await;
  asked.sent_to("alice");

  let alice = asked.info("alice", REPORTED).await;
  assert_eq!(alice.description, "hi alice of friends: 40 no 12");
  assert_eq!(alice.picture.as_deref(), Some(b"friends".as_slice()));
  assert_eq!(figures(&alice), (40, false, 12));

  let bob = asked.info("bob", REPORTED).await;
  assert_eq!((bob.description.as_str(), bob.picture.as_ref()), ("", None));
  assert_eq!(figures(&bob), (6, true, 5), "the rest is real");

  // a request in alice's name from elsewhere gets the base, and nothing of what alice was sent
  let stranger = asked.info("alice", ELSEWHERE).await;
  assert_eq!(stranger.description, "alice default 6 yes 0 0/1 1 {{nope}}");
  assert_eq!(stranger.picture.as_deref(), Some(b"ours".as_slice()));
  assert_eq!(figures(&stranger), (6, true, 0));

  let mallory = asked.info("mallory", REPORTED).await;
  assert_eq!(
    mallory.description,
    "mallory default 0 no 2147483647 0/1 1 {{nope}}"
  );
  assert_eq!(figures(&mallory), (0, false, LARGEST_FIGURE));

  // an answer bound for elsewhere is a stranger's too
  let state = &asked.app.state;
  let elsewhere = state
    .users
    .placement_searching("alice", from(ELSEWHERE).ip())
    .await;
  assert!(elsewhere.stranger && !elsewhere.is_in("friends"));

  let average = asked.app.state.state.current().user.statistics.upload_speed;
  for (username, info, speed) in [
    ("alice", alice, 3 * 1024),
    ("bob", bob, average),
    ("mallory", mallory, average),
  ] {
    let found = asked.found(username).await;
    assert_eq!(
      (found.has_free_upload_slot, found.queue_length),
      (info.has_free_upload_slot, info.queue_length),
      "{username}"
    );
    assert_eq!(found.upload_speed, speed, "{username}");
  }
}

#[tokio::test]
async fn what_was_sent_to_a_user_is_told_only_at_the_address_reported_for_them() {
  // everyone shares enough to be no leecher, so carol is in no group
  let server = Server::start_scripting_statistics(|request| match request {
    ServerRequest::GetUserStats(asked) => vec![ServerResponse::GetUserStats(UserStatistics {
      username: asked.username.clone(),
      stats: UserStats {
        file_count: 10,
        directory_count: 1,
        ..UserStats::default()
      },
    })],
    request => reported(request),
  })
  .await;
  let asked = asked_on(server, "[transfers.groups.friends]\n").await;
  for username in ["alice", "carol", "mallory"] {
    asked.sent_to(username);
    let sent = asked.app.state.uploads.sent().total().files;
    let told = async |at: &str| asked.info(username, at).await.description;
    let theirs = told(REPORTED).await;
    assert!(
      theirs.starts_with(&format!("{username} default "))
        && theirs.contains(&format!(" 1/{sent} ")),
      "{theirs}"
    );
    let elsewhere = told(ELSEWHERE).await;
    assert!(elsewhere.contains(&format!(" 0/{sent} ")), "{elsewhere}");
  }
}

#[tokio::test]
async fn a_leecher_is_told_the_leechers_figures_in_the_first_search_and_gets_no_row() {
  let mut asked = asked(
    "[transfers.groups.leechers.answers]\nqueue_length = 90\n\
     [transfers.groups.friends]\n",
  )
  .await;
  assert_eq!(asked.found("zoe").await.queue_length, 90);
  let app = &asked.app;
  let known = asked
    .server
    .sent_by_now(
      app,
      |request| matches!(request, ServerRequest::GetUserStats(of) if of.username == "zoe"),
    )
    .await;
  assert!(known, "asked about once");
  let status = asked
    .server
    .sent_by_now(
      app,
      |request| matches!(request, ServerRequest::GetStatus(of) if of.username == "zoe"),
    )
    .await;
  assert!(!status, "the answer waited for a status it does not use");
  let (status, _) = app.call("DELETE", "/api/v0/users/zoe", None).await;
  assert_eq!(status, 404, "a searcher is not in the directory");
}

#[tokio::test]
async fn a_user_the_server_is_yet_to_tell_of_is_held_to_a_group_its_word_puts_them_in() {
  let mut asked = asked(
    "[transfers.groups.leechers]\nblocked_from = [\"uploads\"]\n\
     answers = { refusal_reason = \"share first\" }\n\
     [transfers.groups.friends]\n\
     [blocking]\nusers = [\"eve\"]\n",
  )
  .await;
  // nothing is known of either until the server is asked, which says they share nothing
  assert_eq!(
    asked.refused("zoe", SHARED).await.as_deref(),
    Some("share first")
  );
  let found = asked.found("yves").await;
  assert_eq!(
    (found.has_free_upload_slot, found.queue_length),
    (false, LARGEST_FIGURE),
    "a search is answered as a blocked user is told"
  );
  let app = &asked.app;
  asked.server.sent_by_now(app, |_| false).await;
  for blocked in ["eve", "mallory"] {
    assert!(asked.refused(blocked, SHARED).await.is_some());
  }
  let asked_of_them = asked
    .server
    .sent_by_now(app, |request| {
      matches!(request, ServerRequest::GetUserStats(of) if ["eve", "mallory"].contains(&of.username.as_str()))
    })
    .await;
  assert!(!asked_of_them, "a user blocked already is refused at once");
}

#[tokio::test]
async fn a_user_the_server_is_yet_to_tell_of_browses_as_a_group_its_word_puts_them_in() {
  // only alice shares enough to be no leecher
  let server = Server::start_scripting_statistics(|request| match request {
    ServerRequest::GetUserStats(asked) => vec![ServerResponse::GetUserStats(UserStatistics {
      username: asked.username.clone(),
      stats: UserStats {
        file_count: if asked.username == "alice" { 10 } else { 0 },
        directory_count: 1,
        ..UserStats::default()
      },
    })],
    request => reported(request),
  })
  .await;
  let groups =
    "[transfers.groups.leechers]\nblocked_from = [\"browse\"]\n[transfers.groups.friends]\n";
  let asked = asked_on(server, groups).await;
  let edges = edges(&asked.app);
  // nothing is known of anyone until the server is asked
  let listing = browse(&edges, "zoe", from(REPORTED)).await;
  assert!(matches!(listing, BrowseReply::Response(r) if r.directories.is_empty()));
  let folder = RemoteFilename::from("Music\\Album");
  let contents = directory_contents(&edges, "yves", from(REPORTED), &folder).await;
  assert!(contents.is_some_and(|found| found.iter().all(|d| d.files.is_empty())));
  // what the leechers are not shown is there
  let contents = directory_contents(&edges, "alice", from(REPORTED), &folder).await;
  assert!(contents.is_some_and(|found| found.iter().any(|d| !d.files.is_empty())));
}

#[tokio::test]
async fn a_reason_of_the_groups_replaces_a_days_limit_and_never_another_refusals() {
  let limited = "upload = { limits = { queued = { files = 1 }, daily = { files = 1 } } }\n";
  let asked = asked(&format!(
    "[transfers.groups.friends]\n{limited}\
     answers = {{ refusal_reason = \"not now {{{{user}}}}, {{{{queue_length}}}} wait\", \
     queue_length = 8 }}\n\
     [transfers.groups.buddies]\n{limited}answers = {{ refusal_reason = \"\" }}\n\
     [blocking]\nrefusal_reason = \"no, {{{{user}}}} of {{{{group}}}}\"\n"
  ))
  .await;
  for username in ["alice", "bob"] {
    asked.one_today(username).await;
  }
  let told = async |username: &str, filename: &str| asked.refused(username, filename).await;

  assert_eq!(
    told("alice", SHARED).await.as_deref(),
    Some("not now alice, 8 wait")
  );
  assert_eq!(
    told("bob", SHARED).await.as_deref(),
    Some("Too many files today"),
    "an empty reason is the built-in one"
  );
  asked.one_queued("alice").await;
  assert_eq!(
    told("alice", SHARED).await.as_deref(),
    Some("Too many files"),
    "clients ask again after this one"
  );
  assert_eq!(
    told("mallory", SHARED).await.as_deref(),
    Some("no, mallory of default")
  );
  for not_there in ["Music\\Album\\02.mp3", "Music\\..\\secret.txt"] {
    assert_eq!(
      told("alice", not_there).await.as_deref(),
      Some(NOT_SHARED),
      "{not_there}"
    );
  }
  asked.app.state.uploads.set_backlog(2, 90_001.0);
  assert_eq!(
    told("alice", SHARED).await.as_deref(),
    Some("Overwhelmed with requests; try again later.")
  );
}

#[tokio::test]
async fn a_text_names_the_group_that_sets_it_whatever_group_ranks_above() {
  let asked = asked(
    "[transfers]\ngroup_order = [\"friends\", \"jazz\", \"buddies\", \"leechers\"]\n\
     [transfers.groups.friends]\nupload = { limits = { daily = { files = 1 } } }\n\
     [transfers.groups.jazz.answers]\nrefusal_reason = \"no more, {{group}}\"\n\
     [transfers.groups.buddies.answers]\ndescription = \"hi {{group}}\"\n",
  )
  .await;
  let app = &asked.app;
  for (path, body) in [
    ("groups", Some(json!({ "groups": ["friends", "jazz"] }))),
    ("buddy", None),
  ] {
    let path = format!("/api/v0/users/alice/{path}");
    let (status, answer) = app.call("PUT", &path, body).await;
    assert_eq!(status, 204, "{path}: {answer}");
  }
  asked.one_today("alice").await;

  assert_eq!(
    asked.info("alice", REPORTED).await.description,
    "hi buddies"
  );
  assert_eq!(
    asked.refused("alice", SHARED).await.as_deref(),
    Some("no more, jazz")
  );
  let (_, alice) = app.call("GET", "/api/v0/profile/preview/alice", None).await;
  let made_up = previewed_in(app, &["friends", "jazz", "buddies"]).await;
  for preview in [alice, made_up] {
    assert_eq!(
      (&preview["description"], &preview["group"]),
      (&json!("hi buddies"), &json!("friends"))
    );
  }
}

#[tokio::test]
async fn made_up_figures_change_neither_the_queue_nor_the_slots() {
  let asked = asked(
    "[transfers.groups.friends.answers]\n\
     upload_slots = 0\nfree_slot = \"no\"\nqueue_length = 500\nqueue_place = 77\n",
  )
  .await;
  assert_eq!(
    figures(&asked.info("alice", REPORTED).await),
    (0, false, 500)
  );
  let uploads = &asked.app.state.uploads;
  let before = uploads.default_forecast();
  assert_eq!((before.total_slots, before.free_slots), (6, 6));
  assert_eq!(asked.refused("alice", SHARED).await, None, "queued");

  let waiting = "Music\\Album\\03.mp3";
  uploads.queue_upload(Uuid::new_v4(), "alice", waiting);
  assert!(uploads.place("alice", waiting).unwrap() < 77);
  assert_eq!(asked.place("alice", REPORTED, waiting).await, Some(77));
  assert_eq!(asked.place("alice", ELSEWHERE, waiting).await, None);
  assert_eq!(
    asked.place("alice", REPORTED, "Music\\Album\\04.mp3").await,
    None,
    "a file that does not wait has no place"
  );
  assert_eq!(asked.place("mallory", REPORTED, waiting).await, None);
}

#[tokio::test]
async fn a_blocked_user_is_told_the_fixed_figures_whatever_their_groups() {
  let asked = asked(
    "[transfers.groups.friends.answers]\ndescription = \"hi\"\npicture = \"\"\n\
     upload_slots = 40\nfree_slot = \"yes\"\nqueue_length = 2\nupload_speed = 3\nqueue_place = 9\n\
     refusal_reason = \"ask later\"\n",
  )
  .await;
  let groups = json!({ "groups": ["friends"] });
  let (status, _) = asked
    .app
    .call("PUT", "/api/v0/users/mallory/groups", Some(groups))
    .await;
  assert_eq!(status, 204);
  let info = asked.info("mallory", REPORTED).await;
  assert_eq!(
    info.description,
    "mallory default 0 no 2147483647 0/0 1 {{nope}}"
  );
  assert_eq!(info.picture.as_deref(), Some(b"ours".as_slice()));
  assert_eq!(figures(&info), (0, false, LARGEST_FIGURE));
  let found = asked.found("mallory").await;
  assert_eq!(
    (found.has_free_upload_slot, found.queue_length),
    (false, LARGEST_FIGURE)
  );
  assert_ne!(found.upload_speed, 3 * 1024);
  assert_eq!(
    asked.refused("mallory", SHARED).await.as_deref(),
    Some(NOT_SHARED)
  );
}

#[tokio::test]
async fn a_blocking_group_tells_its_own_answers_and_a_block_the_default_ones() {
  let asked = asked(
    "[transfers.groups.friends]\n\
     [transfers.groups.israel]\nblocked_from = [\"uploads\"]\n\
     answers = { refusal_reason = \"not here, {{group}}\", upload_slots = 3 }\n\
     [transfers.groups.quiet]\nblocked_from = [\"searches\"]\n\
     answers = { description = \"hush {{group}}\" }\n\
     [blocking]\nusers = [\"eve\", \"trent\"]\nrefusal_reason = \"no, {{group}}\"\n",
  )
  .await;
  for (username, group) in [("zoe", "israel"), ("eve", "israel"), ("yves", "quiet")] {
    let groups = json!({ "groups": [group] });
    let path = format!("/api/v0/users/{username}/groups");
    let (status, body) = asked.app.call("PUT", &path, Some(groups)).await;
    assert_eq!(status, 204, "{username}: {body}");
  }

  assert_eq!(
    asked.refused("zoe", SHARED).await.as_deref(),
    Some("not here, israel")
  );
  assert_eq!(
    asked.refused("eve", SHARED).await.as_deref(),
    Some("not here, israel"),
    "the group's reason over the configuration's"
  );
  assert_eq!(
    asked.refused("trent", SHARED).await.as_deref(),
    Some("no, default"),
    "blocked by the configuration alone"
  );
  assert_eq!(
    asked.refused("mallory", SHARED).await.as_deref(),
    Some("no, default"),
    "in no blocking group"
  );
  assert_eq!(
    figures(&asked.info("zoe", REPORTED).await),
    (3, false, LARGEST_FIGURE)
  );
  let found = asked.found("zoe").await;
  assert_eq!(
    (found.has_free_upload_slot, found.queue_length),
    (false, LARGEST_FIGURE)
  );

  assert_eq!(
    asked.refused("yves", SHARED).await,
    None,
    "blocked from searches alone"
  );
  assert_eq!(asked.info("yves", REPORTED).await.description, "hush quiet");
  let query = SearchQuery::parse("album");
  let answered = search(&edges(&asked.app), "yves", 7, &query).await;
  assert!(
    !matches!(answered, Some(SearchReply::Matches(_))),
    "{answered:?}"
  );
}

#[tokio::test]
async fn a_preview_is_what_the_user_is_sent_and_names_the_group_of_each_value() {
  let asked = asked(
    "[transfers]\ngroup_order = [\"friends\", \"buddies\", \"leechers\"]\n\
     [transfers.groups.friends.answers]\n\
     description = \"hi {{user}}, {{files_sent_to_user}} sent\"\npicture = \"FRIENDS_PICTURE\"\n\
     queue_length = 12\n\
     [transfers.groups.buddies.answers]\npicture = \"\"\nupload_slots = 9\n",
  )
  .await;
  asked.sent_to("alice");
  let app = &asked.app;
  let (status, _) = app.call("PUT", "/api/v0/users/alice/buddy", None).await;
  assert_eq!(status, 204);
  let none = json!(null);
  for (username, group, sources) in [
    (
      "alice",
      "friends",
      [
        json!("friends"),
        json!("friends"),
        json!("buddies"),
        none.clone(),
        json!("friends"),
      ],
    ),
    (
      "bob",
      "buddies",
      [
        none.clone(),
        json!("buddies"),
        json!("buddies"),
        none.clone(),
        none.clone(),
      ],
    ),
    ("mallory", "default", [(); 5].map(|()| none.clone())),
  ] {
    let path = format!("/api/v0/profile/preview/{username}");
    let (status, preview) = app.call("GET", &path, None).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["group"], group);
    assert_eq!(preview["blocked"], username == "mallory");
    let [description, picture, slots, free, queue] = sources;
    assert_eq!(
      preview["sources"],
      json!({
        "description": description, "picture": picture, "uploadSlots": slots,
        "freeUploadSlot": free, "queueLength": queue,
      }),
      "{username}"
    );
    let sent = asked.info(username, REPORTED).await;
    assert_eq!(preview["description"], sent.description);
    assert_eq!(
      (
        &preview["uploadSlots"],
        &preview["freeUploadSlot"],
        &preview["queueLength"]
      ),
      (
        &json!(sent.upload_slots),
        &json!(sent.has_free_upload_slot),
        &json!(sent.queue_length)
      ),
      "{username}"
    );
    let shown = match preview["pictureUrl"].as_str() {
      Some(url) => {
        let answer = app.send(reseek::testing::request("GET", url, None)).await;
        assert_eq!(answer.status, 200, "{url}");
        Some(answer.body.to_vec())
      }
      None => None,
    };
    assert_eq!(
      shown,
      sent.picture.map(|picture| picture.to_vec()),
      "{username}"
    );
  }
}

#[tokio::test]
async fn a_preview_of_someone_never_seen_makes_them_no_user_we_know() {
  let asked = asked(
    "[transfers.groups.leechers.answers]\nqueue_length = 90\n\
     [transfers.groups.friends]\n",
  )
  .await;
  let path = "/api/v0/profile/preview/zoe";
  let (status, preview) = asked.app.call("GET", path, None).await;
  assert_eq!(status, 200, "{preview}");
  assert_eq!(
    (&preview["group"], &preview["queueLength"]),
    (&json!("leechers"), &json!(90)),
    "the server is asked what they share"
  );
  let (status, _) = asked.app.call("DELETE", "/api/v0/users/zoe", None).await;
  assert_eq!(status, 404, "looked at only");

  let offline = reseek::testing::app(TRUSTED, &[]).await;
  let (status, preview) = offline.call("GET", path, None).await;
  assert_eq!(status, 200, "{preview}");
  assert_eq!(preview["group"], "default", "nothing is known of them");
}

/// The preview for a user made up in `groups`.
async fn previewed_in(app: &TestApp, groups: &[&str]) -> Value {
  let query: Vec<String> = groups.iter().map(|name| format!("group={name}")).collect();
  let path = format!("/api/v0/profile/preview?{}", query.join("&"));
  let (status, preview) = app.call("GET", &path, None).await;
  assert_eq!(status, 200, "{groups:?}: {preview}");
  preview
}

/// The groups the text, the slots and the queue length of `preview` come from.
fn origins(preview: &Value) -> [&Value; 3] {
  let sources = &preview["sources"];
  [
    &sources["description"],
    &sources["uploadSlots"],
    &sources["queueLength"],
  ]
}

#[tokio::test]
async fn a_preview_in_groups_is_what_a_member_of_them_all_is_sent() {
  let asked = asked(
    "[transfers]\ngroup_order = [\"privileged\", \"friends\", \"jazz\"]\n\
     [transfers.groups.friends]\nupload = { slots = 3 }\n\
     answers = { description = \"{{group}} {{slots}} {{files_sent_to_user}} {{shared_files}}\", \
     queue_length = 12 }\n\
     [transfers.groups.jazz]\nupload = { slots = 2 }\n\
     answers = { free_slot = \"no\", queue_length = 5 }\n\
     [shares.visible_to]\nMusic = [\"friends\"]\n",
  )
  .await;
  let app = &asked.app;
  let ours = app.state.network.client().username().unwrap();
  asked.sent_to(&ours);

  let both = previewed_in(app, &["jazz", "friends"]).await;
  assert_eq!(both["description"], "friends 3 0 1");
  assert_eq!(both["queueLength"], 12, "the higher of the two that set it");
  assert_eq!(both["freeUploadSlot"], false, "the lower sets it alone");
  assert_eq!(both["sources"]["freeUploadSlot"], "jazz");
  assert_eq!(
    origins(&both),
    [&json!("friends"), &json!(null), &json!("friends")]
  );
  assert_eq!(previewed_in(app, &["friends", "jazz", "jazz"]).await, both);

  let groups = json!({ "groups": ["friends", "jazz"] });
  let (status, _) = app
    .call("PUT", "/api/v0/users/alice/groups", Some(groups))
    .await;
  assert_eq!(status, 204);
  let (_, mut alice) = app.call("GET", "/api/v0/profile/preview/alice", None).await;
  assert_eq!(alice["username"], "alice");
  alice["username"] = json!(ours);
  assert_eq!(both, alice);

  let base = previewed_in(app, &[]).await;
  assert_eq!(
    base["description"],
    format!("{ours} default 6 yes 0 0/1 0 {{{{nope}}}}")
  );
  assert_eq!(origins(&base), [&json!(null); 3]);
  assert_eq!(previewed_in(app, &["default"]).await, base);

  let privileged = previewed_in(app, &["privileged", "jazz"]).await;
  assert_eq!(
    (&privileged["group"], &privileged["uploadSlots"]),
    (&json!("privileged"), &json!(6)),
    "in the queue of the privileged"
  );
  assert_eq!(privileged["queueLength"], 5);

  let (status, refused) = app
    .call("GET", "/api/v0/profile/preview?group=jazz&group=jaz", None)
    .await;
  assert_eq!(status, 400);
  assert!(refused["detail"].as_str().unwrap().contains("'jaz'"));
}

#[tokio::test]
async fn a_preview_as_blocked_counts_no_other_group() {
  let asked = asked(
    "[transfers.groups.friends]\nupload = { slots = 3 }\n\
     answers = { description = \"hi\", upload_slots = 40 }\n",
  )
  .await;
  let ours = asked.app.state.network.client().username().unwrap();
  let path = "/api/v0/profile/preview?group=friends&group=privileged&blocked=true";
  let (status, blocked) = asked.app.call("GET", path, None).await;
  assert_eq!(status, 200, "{blocked}");
  assert_eq!(
    (&blocked["group"], &blocked["blocked"]),
    (&json!("default"), &json!(true))
  );
  assert_eq!(
    blocked["description"],
    format!("{ours} default 0 no 2147483647 0/0 0 {{{{nope}}}}"),
    "a blocked user sees no shares"
  );
  assert_eq!(origins(&blocked), [&json!(null); 3]);
}

#[tokio::test]
async fn a_preview_counts_every_group_chosen_however_its_members_are_found() {
  // no country database
  let app = reseek::testing::app(
    &format!(
      "{TRUSTED}[transfers]\ngroup_order = [\"nordic\", \"alps\", \"buddies\", \"leechers\"]\n\
       [transfers.groups.leechers.answers]\nqueue_length = 90\n\
       [transfers.groups]\n\
       alps = {{ countries = [\"CH\", \"AT\"], answers = {{ upload_slots = 4 }} }}\n\
       nordic = {{ countries = [\"se\", \"NO\"], \
       answers = {{ description = \"{{{{user}}}} in {{{{country}}}}\" }} }}\n\
       swedes = {{ countries = [\"SE\"], answers = {{ free_slot = \"no\" }} }}\n"
    ),
    &[],
  )
  .await;
  let preview = previewed_in(&app, &["leechers", "alps", "nordic"]).await;
  assert_eq!(preview["countryCode"], "SE");
  assert_eq!(preview["description"], "user in SE", "logged out");
  assert_eq!(
    origins(&preview),
    [&json!("nordic"), &json!("alps"), &json!("leechers")]
  );
  assert_eq!(
    preview["sources"]["freeUploadSlot"],
    json!(null),
    "swedes was not chosen"
  );
  assert_eq!(previewed_in(&app, &["alps"]).await["countryCode"], "CH");
  assert_eq!(
    previewed_in(&app, &["leechers"]).await["countryCode"],
    json!(null)
  );
}

#[tokio::test]
async fn a_preview_in_groups_leaves_no_trace() {
  let mut asked = asked(
    "[transfers.groups]\nfriends = {}\nnordic = { countries = [\"SE\"] }\n\
     [transfers.groups.leechers.answers]\ndescription = \"{{sent_to_user}} {{country}}\"\n",
  )
  .await;
  let app = &asked.app;
  let ours = app.state.network.client().username().unwrap();
  // what the login asked of our own name is not the preview's
  asked.server.sent_by_now(app, |_| false).await;
  for groups in [&[][..], &["friends", "nordic", "leechers", "privileged"]] {
    previewed_in(app, groups).await;
  }
  let path = "/api/v0/profile/preview?blocked=true";
  let (status, blocked) = app.call("GET", path, None).await;
  assert_eq!((status, &blocked["blocked"]), (200, &json!(true)));
  let asked_of_us = asked
    .server
    .sent_by_now(app, |request| match request {
      ServerRequest::GetUserStats(of) => of.username == ours,
      ServerRequest::GetStatus(of) => of.username == ours,
      ServerRequest::GetPeerAddress(of) => of.username == ours,
      ServerRequest::WatchUser(of) => of.username == ours,
      _ => false,
    })
    .await;
  assert!(!asked_of_us);
  assert!(app.state.activity.snapshot().is_empty());
  let (status, _) = app
    .call("DELETE", &format!("/api/v0/users/{ours}"), None)
    .await;
  assert_eq!(status, 404, "no row was made");
}
