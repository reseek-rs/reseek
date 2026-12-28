//! What users of different groups are told of this account in place of what everyone is told: the
//! text, the picture and the figures of our user info and of a search's answer, a place in the
//! queue, and the reason a download is refused, asked as members, as a stranger in a member's name
//! and as a blocked user.

use api_types::transfers::{TransferDirection, TransferOutcome, TransferStates};
use chrono::Utc;
use reseek::testing::soulseek::Server;
use reseek::testing::{SCAN, TRUSTED, TestApp};
use reseek_config::NOT_SHARED;
use reseek_peers::{enqueue_download, place_in_queue, search, user_info};
use reseek_shares::testing::eventually;
use reseek_transfer_records::Record;
use reseek_transfer_records::fixtures::{Row, insert};
use reseek_transfer_records::state::State;
use reseek_uploads::NotQueued;
use reseek_users::testing::country::database;
use serde_json::json;
use soulseek_client::handler::{Matches, SearchReply};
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
      TransferStates::Completed(TransferOutcome::Succeeded),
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
      TransferStates::QueuedLocally,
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
    "[transfers.groups]\norder = [\"friends\", \"buddies\", \"leechers\"]\n\
     [transfers.groups.user_defined.friends.answers]\n\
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
    "mallory blacklisted 0 no 2147483647 0/1 1 {{nope}}"
  );
  assert_eq!(figures(&mallory), (0, false, i32::MAX as u32));

  // an answer bound for elsewhere is a stranger's too
  let state = &asked.app.state;
  let elsewhere = state
    .users
    .placement_searching(state.network.client(), "alice", from(ELSEWHERE).ip())
    .await;
  assert!(elsewhere.stranger && !elsewhere.is_in("friends"));

  let average = asked
    .app
    .state
    .state
    .current()
    .user
    .statistics
    .average_speed;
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
  let asked = asked_on(server, "[transfers.groups.user_defined.friends]\n").await;
  for (username, group) in [
    ("alice", "friends"),
    ("carol", "default"),
    ("mallory", "blacklisted"),
  ] {
    asked.sent_to(username);
    let sent = asked.app.state.uploads.sent().total().files;
    let told = async |at: &str| asked.info(username, at).await.description;
    let theirs = told(REPORTED).await;
    assert!(
      theirs.starts_with(&format!("{username} {group} "))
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
     [transfers.groups.user_defined.friends]\n",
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
async fn a_reason_of_the_groups_replaces_a_days_limit_and_never_another_refusals() {
  let limited = "upload = { limits = { queued = { files = 1 }, daily = { files = 1 } } }\n";
  let asked = asked(&format!(
    "[transfers.groups.user_defined.friends]\n{limited}\
     answers = {{ refusal_reason = \"not now {{{{user}}}}, {{{{queue_length}}}} wait\", \
     queue_length = 8 }}\n\
     [transfers.groups.buddies]\n{limited}answers = {{ refusal_reason = \"\" }}\n\
     [transfers.groups.blacklisted.answers]\nrefusal_reason = \"no, {{{{user}}}}\"\n"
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
    Some("no, mallory")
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
async fn a_member_of_a_group_with_no_slots_is_refused_with_its_reason() {
  let asked = asked(
    "[transfers.groups.user_defined.friends]\nupload = { slots = \"none\" }\n\
     answers = { refusal_reason = \"closed to {{user}}\" }\n\
     [transfers.groups.user_defined.quiet]\nupload = { slots = \"none\" }\n",
  )
  .await;
  let (status, _) = asked
    .app
    .call(
      "PUT",
      "/api/v0/users/carol/groups",
      Some(json!({ "groups": ["quiet"] })),
    )
    .await;
  assert_eq!(status, 204);
  assert_eq!(figures(&asked.info("alice", REPORTED).await), (0, false, 0));
  assert_eq!(
    asked.refused("alice", SHARED).await.as_deref(),
    Some("closed to alice")
  );
  assert_eq!(
    asked.refused("carol", SHARED).await.as_deref(),
    Some(NOT_SHARED),
    "worded as a block when no group says otherwise"
  );
  reseek_users::testing::reported(&asked.app.state.users).update("alice", true, |facts| {
    facts.privileged = true;
  });
  assert_eq!(asked.refused("alice", SHARED).await, None);
}

#[tokio::test]
async fn a_country_is_refused_but_for_the_buddies_above_it() {
  let dir = tempfile::tempdir().unwrap();
  let countries = dir.path().join("country.mmdb");
  std::fs::write(&countries, database(&[("198.51.100.0/24", "SE")])).unwrap();
  let asked = asked(&format!(
    "[users]\ncountry_database = '{}'\n[transfers.groups.user_defined]\nfriends = {{}}\n\
     closed = {{ countries = [\"SE\"], upload = {{ slots = \"none\" }}, \
     answers = {{ refusal_reason = \"not in {{{{country}}}}\" }} }}\n",
    countries.display()
  ))
  .await;
  let countries = &asked.app.state.countries;
  eventually("the country database loaded", async || {
    countries.of(from(REPORTED).ip()).is_some()
  })
  .await;
  assert_eq!(
    asked.refused("carol", SHARED).await.as_deref(),
    Some("not in SE")
  );
  assert_eq!(asked.refused("bob", SHARED).await, None, "a buddy");
}

#[tokio::test]
async fn made_up_figures_change_neither_the_queue_nor_the_slots() {
  let asked = asked(
    "[transfers.groups.user_defined.friends.answers]\n\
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
async fn a_blocked_user_is_told_what_is_set_for_them_whatever_their_groups() {
  let asked = asked(
    "[transfers.groups.user_defined.friends.answers]\nupload_slots = 40\nupload_speed = 3\n\
     [transfers.groups.blacklisted.answers]\ndescription = \"\"\nupload_slots = \"real\"\n\
     free_slot = \"yes\"\nqueue_length = 2\nqueue_place = 9\n",
  )
  .await;
  let groups = json!({ "groups": ["friends"] });
  let (status, _) = asked
    .app
    .call("PUT", "/api/v0/users/mallory/groups", Some(groups))
    .await;
  assert_eq!(status, 204);
  let info = asked.info("mallory", REPORTED).await;
  assert_eq!(info.description, "");
  assert_eq!(figures(&info), (6, true, 2));
  let found = asked.found("mallory").await;
  assert_eq!((found.has_free_upload_slot, found.queue_length), (true, 2));
  assert_ne!(found.upload_speed, 3 * 1024);
  assert_eq!(asked.place("mallory", REPORTED, SHARED).await, Some(9));
}

#[tokio::test]
async fn a_preview_is_what_the_user_is_sent_and_names_the_group_of_each_value() {
  let asked = asked(
    "[transfers.groups]\norder = [\"friends\", \"buddies\", \"leechers\"]\n\
     [transfers.groups.user_defined.friends.answers]\n\
     description = \"hi {{user}}, {{files_sent_to_user}} sent\"\npicture = \"FRIENDS_PICTURE\"\n\
     queue_length = 12\n\
     [transfers.groups.buddies.answers]\npicture = \"\"\nupload_slots = 9\n\
     [transfers.groups.blacklisted.answers]\nqueue_length = 2\n",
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
    (
      "mallory",
      "blacklisted",
      // a block tells of no slots until something else is set
      [
        none.clone(),
        none.clone(),
        json!("blacklisted"),
        json!("blacklisted"),
        json!("blacklisted"),
      ],
    ),
  ] {
    let path = format!("/api/v0/profile/preview/{username}");
    let (status, preview) = app.call("GET", &path, None).await;
    assert_eq!(status, 200, "{preview}");
    assert_eq!(preview["group"], group);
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
     [transfers.groups.user_defined.friends]\n",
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
