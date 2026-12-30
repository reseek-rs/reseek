//! The users directory and its blocks on their own: the listing's filters and sorts, the expiry
//! sweep, the pictures and info kept, what a user's groups let them see, buddies, the blocklist
//! file and forgetting a user.

use std::collections::{BTreeMap, BTreeSet};

use api_types::Page;
use api_types::auth::{Principal, Role, Via};
use api_types::events::{Event, EventType, UnblockReason};
use api_types::transfers::{SortOrder, TransferDirection};
use api_types::transfers::{TransferOutcome, TransferState};
use api_types::users::blocking::{Block, BlockRequest, BlockScope, BlockSource};
use api_types::users::{Buddy, BuddyChange, UserListQuery, UserPresence, UserSort, UserSummary};
use chrono::Utc;
use http::StatusCode;
use reseek_shares::testing::{PATIENCE, eventually};
use reseek_transfer_records::fixtures::{Row, insert};

use crate::store::Change;
use crate::testing::harness::{Harness, directory};
use crate::testing::hold_summary;
use crate::{BlockingService, Directory, Touch, blocking, info, touch};

const CONFIG: &str = "[soulseek]\nusername = \"me\"\n\
                      [blocking]\nusers = [\"mallory\"]\n\
                      [transfers.groups.friends]\ncolor = \"teal\"\n\
                      [transfers.groups.vip.upload]\nslots = 2\n";

fn query() -> UserListQuery {
  serde_json::from_value(serde_json::json!({})).unwrap()
}

fn names(list: Page<UserSummary>) -> Vec<String> {
  list.items.into_iter().map(|u| u.user.username).collect()
}

/// The administrator a block is made as.
fn admin() -> Principal {
  Principal {
    subject: "local:admin".into(),
    name: "admin".into(),
    role: Role::Administrator,
    via: Via::Local,
  }
}

/// A block request with nothing in it, as `{}` reads.
fn block_request(body: serde_json::Value) -> BlockRequest {
  serde_json::from_value(body).unwrap()
}

/// A block of `username` from uploads by the administrator, which ended `ago` seconds before
/// `now`.
fn ended(username: &str, now: chrono::DateTime<Utc>, ago: i64) -> Block {
  Block {
    username: username.into(),
    reason: String::new(),
    scopes: vec![BlockScope::Uploads],
    addresses: Vec::new(),
    created_at: Some(now),
    expires_at: Some(now - chrono::Duration::seconds(ago)),
    created_by: Some("admin".into()),
    source: BlockSource::Api,
  }
}

/// Stores `block` as made before it expired.
async fn store_block(directory: &Directory, block: Block) {
  let stored = block.clone();
  directory
    .db
    .write(move |conn| blocking::store(conn, &stored, Utc::now(), &Default::default()))
    .await
    .unwrap();
  directory.blocks.set(&block);
}

/// Whether `username` has a row.
async fn known(directory: &Directory, username: &str) -> bool {
  directory.profile(username).await.unwrap().user.known
}

#[tokio::test]
async fn the_directory_filters_and_sorts_with_buddies_first() {
  let harness = directory(CONFIG).await;
  let (directory, transfers) = (&harness.directory, &harness.transfers);
  for (name, notes) in [("alice", ""), ("Bob", "Plays JAZZ"), ("carol", "")] {
    directory
      .change(name, Change::Notes(notes.into()))
      .await
      .unwrap();
  }
  directory
    .change("carol", Change::Groups(vec!["jazzy".into()]))
    .await
    .unwrap();
  directory
    .change("alice", Change::Buddy(Some(Buddy::default())))
    .await
    .unwrap();
  // reported an hour ago, so Bob was not seen later than the others
  let reported = Utc::now() - chrono::Duration::hours(1);
  let away = touch::Pending {
    seen_at: Some(reported),
    status: Some((UserPresence::Away, false, reported)),
    ..Default::default()
  };
  let batch = BTreeMap::from([("Bob".to_string(), away)]);
  directory
    .db
    .write(move |conn| touch::write(conn, &batch, &Default::default()))
    .await
    .unwrap();
  let upload = |name: &str| {
    Row::new(
      name,
      TransferDirection::Upload,
      TransferState::Completed(TransferOutcome::Succeeded),
    )
  };
  insert(
    transfers,
    vec![upload("carol"), upload("carol"), upload("Bob")],
  )
  .await;

  let mut by_name = query();
  by_name.sort = UserSort::Username;
  assert_eq!(
    names(directory.list(by_name.clone()).await.unwrap()),
    ["alice", "Bob", "carol"],
    "buddies first, then by name"
  );
  by_name.order = Some(SortOrder::Desc);
  assert_eq!(
    names(directory.list(by_name).await.unwrap()),
    ["alice", "carol", "Bob"]
  );
  let mut jazz = query();
  jazz.q = Some("JaZz".into());
  assert_eq!(
    names(directory.list(jazz).await.unwrap()),
    ["carol", "Bob"],
    "notes and group names in any case, the latest seen first"
  );
  let mut presence = query();
  presence.presence = Some(UserPresence::Away);
  assert_eq!(names(directory.list(presence).await.unwrap()), ["Bob"]);
  let mut uploads = query();
  uploads.sort = UserSort::Uploads;
  uploads.has_transfers = Some(true);
  let list = directory.list(uploads).await.unwrap();
  assert_eq!(list.total, 2);
  assert_eq!(
    names(list),
    ["carol", "Bob"],
    "most succeeded uploads first"
  );
  let mut idle = query();
  idle.has_transfers = Some(false);
  idle.limit = 1;
  let page = directory.list(idle).await.unwrap();
  assert_eq!(page.total, 1);
  assert_eq!(names(page), ["alice"]);

  let mut grouped = query();
  grouped.group = Some("jazzy".into());
  assert_eq!(
    names(directory.list(grouped.clone()).await.unwrap()),
    ["carol"]
  );
  grouped.group = Some("buddies".into());
  assert_eq!(
    names(directory.list(grouped.clone()).await.unwrap()),
    ["alice"]
  );
  grouped.group = Some("default".into());
  assert_eq!(
    names(directory.list(grouped).await.unwrap()),
    ["alice", "carol", "Bob"],
    "everyone is in default"
  );
  let mut buddies = query();
  buddies.buddy = Some(true);
  assert_eq!(names(directory.list(buddies).await.unwrap()), ["alice"]);
  directory
    .block(
      &admin(),
      "carol",
      block_request(serde_json::json!({})),
      None,
    )
    .await
    .unwrap();
  let mut blocked = query();
  blocked.blocked = Some(true);
  assert_eq!(
    names(directory.list(blocked.clone()).await.unwrap()),
    ["carol"]
  );
  blocked.blocked = Some(false);
  assert_eq!(
    names(directory.list(blocked).await.unwrap()),
    ["alice", "Bob"]
  );
  let mut first = query();
  first.sort = UserSort::FirstSeen;
  first.order = Some(SortOrder::Asc);
  assert_eq!(
    names(directory.list(first).await.unwrap()),
    ["alice", "Bob", "carol"],
    "buddies first, then in the order they were first seen"
  );
  insert(
    transfers,
    vec![Row::new(
      "carol",
      TransferDirection::Download,
      TransferState::Completed(TransferOutcome::Succeeded),
    )],
  )
  .await;
  let mut downloads = query();
  downloads.sort = UserSort::Downloads;
  assert_eq!(
    names(directory.list(downloads).await.unwrap()),
    ["alice", "carol", "Bob"],
    "most succeeded downloads first after the buddies"
  );
}

#[tokio::test]
async fn the_directory_never_lists_the_servers_reserved_name() {
  let harness = directory(CONFIG).await;
  let directory = &harness.directory;
  for name in ["server", "serverfan"] {
    directory
      .change(name, Change::Buddy(Some(Buddy::default())))
      .await
      .unwrap();
  }
  let mut asked = query();
  asked.q = Some("server".into());
  assert_eq!(names(directory.list(asked).await.unwrap()), ["serverfan"]);
}

#[tokio::test]
async fn the_users_retention_sets_the_cutoff_of_forgetting() {
  let config = format!("[retention]\nusers = \"1d\"\n{CONFIG}");
  let harness = directory(&config).await;
  let directory = &harness.directory;
  let seen = |days| touch::Pending {
    seen_at: Some(Utc::now() - chrono::Duration::days(days)),
    creates: true,
    ..Default::default()
  };
  let batch = BTreeMap::from([
    ("gone".to_string(), seen(3)),
    ("recent".to_string(), seen(0)),
  ]);
  directory
    .db
    .write(move |conn| touch::write(conn, &batch, &Default::default()))
    .await
    .unwrap();
  assert_eq!(directory.forget_unseen().await.unwrap(), 1);
}

#[tokio::test]
async fn an_expired_block_is_swept_with_its_event() {
  let harness = directory(CONFIG).await;
  let (directory, events) = (&harness.directory, &harness.events);
  let (seen, mut received) = tokio::sync::mpsc::unbounded_channel();
  events.subscribe("test", Some(EventType::UserUnblocked), move |record| {
    let seen = seen.clone();
    async move {
      seen.send(record).unwrap();
      Ok(())
    }
  });
  store_block(directory, ended("alice", Utc::now(), 1)).await;
  assert!(
    !directory.is_blocked("alice", None, BlockScope::Uploads),
    "expired already"
  );
  let unblocked = directory.unblock(&admin(), "alice").await.unwrap_err();
  assert_eq!(
    unblocked.status(),
    StatusCode::NOT_FOUND,
    "an expired block is not lifted, the sweep ends it"
  );
  directory.expire_blocks().await;
  let record = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv())
    .await
    .unwrap()
    .unwrap();
  match &record.event {
    Event::UserUnblocked(unblocked) => {
      assert_eq!(unblocked.username, "alice");
      assert_eq!(unblocked.reason, UnblockReason::Expired);
    }
    other => panic!("{other:?}"),
  }
  let left = directory
    .db
    .read(|conn| blocking::stored_of(conn, "alice"))
    .await;
  assert_eq!(left.unwrap(), None);
}

#[tokio::test]
async fn a_block_made_while_the_sweep_ends_the_old_one_stands() {
  let harness = directory(CONFIG).await;
  let directory = &harness.directory;
  let now = Utc::now();
  // bob's block ended first, so the sweep comes to him before alice
  for (username, ago) in [("bob", 2), ("alice", 1)] {
    store_block(directory, ended(username, now, ago)).await;
  }
  let within = PATIENCE;
  // the sweep's pushes wait while the summaries are being built
  let turns = (
    directory.summary_turns.take("bob").await,
    directory.summary_turns.take("alice").await,
  );
  let blocking_again = async {
    tokio::time::timeout(within, async {
      loop {
        let left = directory
          .db
          .read(|conn| blocking::stored_of(conn, "alice"))
          .await
          .unwrap();
        if left.is_none() {
          break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
      }
    })
    .await
    .expect("the sweep never removed the expired block");
    let block = block_request(serde_json::json!({ "scopes": ["uploads"] }));
    directory.block(&admin(), "alice", block, None).await
  };
  let releasing = async {
    eventually("the new block was never taken", async || {
      directory.is_blocked("alice", None, BlockScope::Uploads)
    })
    .await;
    drop(turns);
  };
  let ((), blocked, ()) = tokio::join!(directory.expire_blocks(), blocking_again, releasing);
  blocked.unwrap();
  assert!(directory.is_blocked("alice", None, BlockScope::Uploads));
  assert!(!directory.is_blocked("bob", None, BlockScope::Uploads));
}

#[tokio::test]
async fn a_picture_too_large_or_not_cached_has_no_url() {
  let sent = |picture: &[u8]| info::PeerInfo {
    description: String::new(),
    picture: Some(picture.to_vec()),
    upload_slots: Some(1),
    queue_length: Some(0),
    has_free_slot: true,
  };
  let profile_info = async |directory: &Directory, name: &str| {
    let profile = directory.profile(name).await.unwrap();
    let info = profile.info.unwrap().info;
    (info.has_picture, info.picture_url)
  };
  let limited = directory(&format!("{CONFIG}[users]\npicture_max_bytes = \"8B\"\n")).await;
  limited
    .directory
    .store_info("bob", sent(b"GIF89a, too large"), true)
    .await;
  assert_eq!(
    profile_info(&limited.directory, "bob").await,
    (true, None),
    "a picture too large is not kept"
  );

  let unkept = directory(&format!("{CONFIG}[users]\ncache_pictures = false\n")).await;
  unkept
    .directory
    .store_info("alice", sent(b"GIF89a"), true)
    .await;
  assert_eq!(
    profile_info(&unkept.directory, "alice").await,
    (true, None),
    "pictures are not kept"
  );
}

#[tokio::test]
async fn info_that_only_fills_in_makes_no_row() {
  let harness = directory(CONFIG).await;
  let directory = &harness.directory;
  let said = || info::PeerInfo {
    description: "hello".into(),
    picture: None,
    upload_slots: Some(1),
    queue_length: Some(0),
    has_free_slot: true,
  };
  directory.store_info("alice", said(), false).await;
  assert!(!known(directory, "alice").await);
  directory.set_notes("alice", "kind".into()).await.unwrap();
  directory.store_info("alice", said(), false).await;
  let profile = directory.profile("alice").await.unwrap();
  assert_eq!(profile.info.unwrap().description, "hello");
}

#[tokio::test]
async fn a_change_to_what_a_user_sees_forgets_the_kept_browse_views() {
  let config = format!("{CONFIG}[shares.visible_to]\nPrivate = [\"friends\"]\n");
  let harness = directory(&config).await;
  let (users, shares) = (&harness.directory, &harness.shares);
  let everyone = shares.view(&BTreeSet::new());
  let file = || shares.browse_cache(&everyone);
  let first = file();
  users.set_groups("bob", vec!["vip".into()]).await.unwrap();
  users
    .set_buddy("bob", BuddyChange::default())
    .await
    .unwrap();
  assert_eq!(file(), first, "no share is shown to vip or buddies");
  users
    .set_groups("bob", vec!["vip".into(), "friends".into()])
    .await
    .unwrap();
  let second = file();
  assert_ne!(second, first, "bob sees Private now");
  users.let_go_members("friends").await.unwrap();
  assert_ne!(file(), second, "and no longer");
}

#[tokio::test]
async fn a_share_shown_to_the_privileged_follows_the_servers_word() {
  let config = format!("{CONFIG}[shares.visible_to]\nPrivate = [\"privileged\"]\n");
  let harness = directory(&config).await;
  let (users, shares) = (&harness.directory, &harness.shares);
  let everyone = shares.view(&BTreeSet::new());
  let file = || shares.browse_cache(&everyone);
  let first = file();
  users.privileged_listed(&["bob".to_string()]);
  assert_eq!(users.sees("bob"), ["privileged".to_string()].into());
  assert_eq!(file(), first, "the view bob had is everyone's");
  users.privileged_listed(&[]);
  assert!(users.sees("bob").is_empty());
  assert_ne!(file(), first, "the privileged users' view is forgotten");
}

#[tokio::test]
async fn a_users_groups_change_before_the_summary_that_shows_them_is_pushed() {
  let harness = directory(CONFIG).await;
  let users = harness.directory.clone();
  // the push of the summary waits for this turn
  let turn = hold_summary(&users, "alice").await;
  let changing = tokio::spawn({
    let users = users.clone();
    async move { users.set_groups("alice", vec!["friends".into()]).await }
  });
  eventually("alice is in friends", async || {
    users.placement("alice").is_in("friends")
  })
  .await;
  assert!(!changing.is_finished(), "the summary was pushed already");
  drop(turn);
  changing.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_buddys_presence_moved_while_disconnected_is_told_once_whichever_reply_comes_first() {
  let harness = directory(CONFIG).await;
  let (users, events) = (&harness.directory, &harness.events);
  let (seen, mut received) = tokio::sync::mpsc::unbounded_channel();
  events.subscribe(
    "test",
    Some(EventType::BuddyPresenceChanged),
    move |record| {
      let seen = seen.clone();
      async move {
        seen.send(record).unwrap();
        Ok(())
      }
    },
  );
  let notify = BuddyChange {
    notify_presence: Some(true),
  };
  for name in ["alice", "bob"] {
    users.set_buddy(name, notify).await.unwrap();
  }
  // a user in a group is known, so a status the server pushes is kept
  users
    .set_groups("alice", vec!["friends".into()])
    .await
    .unwrap();
  users
    .status_received("alice", UserPresence::Online, false, false)
    .await;
  users.session_ended();
  users
    .status_received("bob", UserPresence::Online, false, false)
    .await;
  let first = users
    .status_received("alice", UserPresence::Offline, false, false)
    .await;
  assert_eq!(
    first.previous, None,
    "told of here, not again by the caller"
  );
  let again = users
    .status_received("alice", UserPresence::Offline, false, false)
    .await;
  assert_eq!(again.previous, Some(UserPresence::Offline));
  // the reply to our own request is taken by the watch before the event reaches the directory
  users.session_ended();
  users.status_fetched("alice", UserPresence::Online, false, &Default::default());
  let event = users
    .status_received("alice", UserPresence::Online, false, false)
    .await;
  assert_eq!(event.previous, Some(UserPresence::Online));
  users.presence_moved("alice", UserPresence::Online, UserPresence::Away);
  let mut told = Vec::new();
  for _ in 0..3 {
    let record = tokio::time::timeout(std::time::Duration::from_secs(5), received.recv())
      .await
      .unwrap()
      .unwrap();
    match &record.event {
      Event::BuddyPresenceChanged(changed) => {
        told.push((changed.username.clone(), changed.previous, changed.presence));
      }
      other => panic!("{other:?}"),
    }
  }
  let alice = |previous, presence| ("alice".to_string(), previous, presence);
  assert_eq!(
    told,
    [
      alice(UserPresence::Online, UserPresence::Offline),
      alice(UserPresence::Offline, UserPresence::Online),
      alice(UserPresence::Online, UserPresence::Away),
    ],
    "bob's presence was not known before, and each of alice's changes is told once"
  );
}

#[tokio::test]
async fn two_buddy_changes_made_at_once_both_hold() {
  let harness = directory(CONFIG).await;
  let users = &harness.directory;
  let notify = BuddyChange {
    notify_presence: Some(true),
  };
  let (a, b) = tokio::join!(
    users.set_buddy("alice", BuddyChange::default()),
    users.set_buddy("alice", notify)
  );
  a.unwrap();
  b.unwrap();
  let followed = Buddy {
    notify_presence: true,
  };
  assert_eq!(users.buddy("alice"), Some(followed));
  let summary = users.summary("alice").await.unwrap();
  assert_eq!(summary.user.buddy, Some(followed));
}

#[tokio::test]
async fn the_blocklist_turned_on_in_the_file_blocks_at_once_and_waits_for_no_restart() {
  let files = tempfile::tempdir().unwrap();
  let list = files.path().join("blocklist");
  std::fs::write(&list, "203.0.113.0/24\n").unwrap();
  let config = |enabled: bool| {
    format!(
      "[blocking.blocklist]\nenabled = {enabled}\nfile = {:?}\n",
      list.to_str().unwrap()
    )
  };
  let harness = directory(&config(false)).await;
  let ip = "203.0.113.7".parse().unwrap();
  let blocked = || {
    harness
      .directory
      .is_blocked("alice", Some(ip), BlockScope::Uploads)
  };
  assert!(!blocked());
  harness.configure(&config(true)).await;
  eventually("the blocklist was not loaded", async || blocked()).await;
}

/// A directory where alice has a row, and nothing else.
async fn alice_in_the_directory() -> Harness {
  let harness = directory(CONFIG).await;
  harness
    .directory
    .change("alice", Change::Notes("met in #indie".into()))
    .await
    .unwrap();
  harness
}

/// A directory whose touches sent so far are all written: the writer takes them in order, so a
/// touch that makes a row of a new name, sent after them and seen in the directory, was written
/// after them.
async fn touches_written(directory: &Directory) {
  static MARKERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
  let marker = format!(
    "marker{}",
    MARKERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
  );
  directory.touch(&marker, Touch::Transfer).await;
  eventually("the touch writer never wrote the marker", async || {
    known(directory, &marker).await
  })
  .await;
}

#[tokio::test]
async fn a_message_touch_queued_before_a_forget_is_dropped_whatever_comes_after_it() {
  let harness = alice_in_the_directory().await;
  let users = &harness.directory;
  users.touch("alice", Touch::MessageIn).await;
  users.remove("alice", false).await.unwrap();
  // statistics asked for before the forget and answered after it
  let statistics = api_types::state::UserStatistics {
    upload_speed: 1,
    directory_count: 1,
    file_count: 1,
    upload_count: 1,
  };
  users.touch("alice", Touch::Statistics(statistics)).await;
  touches_written(users).await;
  assert!(
    !known(users, "alice").await,
    "the forgotten user is in the directory again"
  );
}

#[tokio::test]
async fn a_second_forget_that_finds_no_row_leaves_the_first_one_standing() {
  let harness = alice_in_the_directory().await;
  let users = &harness.directory;
  users.touch("alice", Touch::MessageIn).await;
  let first = users.remove("alice", false).await;
  let second = users.remove("alice", false).await;
  assert!(first.is_ok());
  assert_eq!(second.unwrap_err().status(), StatusCode::NOT_FOUND);
  touches_written(users).await;
  assert!(
    !known(users, "alice").await,
    "the forgotten user is in the directory again"
  );
}

#[tokio::test]
async fn a_member_of_a_blocking_group_is_blocked_while_they_are_one() {
  let config =
    |blocked_from: &str| format!("[transfers.groups.quiet]\nblocked_from = [{blocked_from}]\n");
  let harness = directory(&config("\"uploads\", \"searches\"")).await;
  let directory = &harness.directory;
  let blocked = |username, scope| directory.is_blocked(username, None, scope);
  assert!(!blocked("alice", BlockScope::Uploads));
  directory
    .change("alice", Change::Groups(vec!["quiet".into()]))
    .await
    .unwrap();
  assert!(blocked("alice", BlockScope::Uploads));
  assert!(blocked("alice", BlockScope::Searches));
  assert!(
    !blocked("alice", BlockScope::Browse),
    "only the group's scopes"
  );
  assert!(!blocked("bob", BlockScope::Uploads));

  directory
    .change("alice", Change::Groups(Vec::new()))
    .await
    .unwrap();
  assert!(
    !blocked("alice", BlockScope::Uploads),
    "out of the group at once, whatever was answered before"
  );
  directory
    .change("alice", Change::Groups(vec!["quiet".into()]))
    .await
    .unwrap();
  harness.configure(&config("\"browse\"")).await;
  eventually("the group's new scopes were not taken", async || {
    !blocked("alice", BlockScope::Uploads) && blocked("alice", BlockScope::Browse)
  })
  .await;
}

#[tokio::test]
async fn a_country_group_blocks_only_while_the_address_is_known() {
  let files = tempfile::tempdir().unwrap();
  let file = files.path().join("country.mmdb");
  let networks = [("192.0.2.0/24", "IL"), ("198.51.100.0/24", "DK")];
  std::fs::write(&file, crate::testing::country::database(&networks)).unwrap();
  let config = format!(
    "[users]\ncountry_database = '{}'\n\
     [transfers.groups.israel]\ncountries = [\"IL\"]\nblocked_from = [\"uploads\"]\n",
    file.display()
  );
  let harness = directory(&config).await;
  let at = |ip: Option<&str>| {
    let ip = ip.map(|ip| ip.parse().unwrap());
    harness
      .directory
      .is_blocked("alice", ip, BlockScope::Uploads)
  };
  assert!(at(Some("192.0.2.7")));
  assert!(!at(Some("198.51.100.7")));
  assert!(!at(None), "no address, no country");
}

#[tokio::test]
async fn the_cheap_check_answers_for_a_member_of_a_blocking_group() {
  let harness = directory("[transfers.groups.quiet]\nblocked_from = [\"searches\"]\n").await;
  let directory = &harness.directory;
  directory
    .change("alice", Change::Groups(vec!["quiet".into()]))
    .await
    .unwrap();
  assert!(directory.remembers_blocked("alice", BlockScope::Searches));
  assert!(!directory.remembers_blocked("alice", BlockScope::Browse));
  assert!(!directory.remembers_blocked("bob", BlockScope::Searches));
}

#[tokio::test]
async fn a_move_that_can_change_a_block_ticks_the_block_moves() {
  let config =
    |blocked_from: &str| format!("[transfers.groups.quiet]\nblocked_from = [{blocked_from}]\n");
  let harness = directory(&config("")).await;
  let directory = &harness.directory;
  let mut moved = directory.blocks_moved();
  directory
    .change("alice", Change::Groups(vec!["quiet".into()]))
    .await
    .unwrap();
  assert!(
    !moved.has_changed().unwrap(),
    "no group blocks, so no move changes a block"
  );
  harness.configure(&config("\"rooms\"")).await;
  tokio::time::timeout(PATIENCE, moved.changed())
    .await
    .expect("a change of the configuration ticks")
    .unwrap();
  moved.mark_unchanged();
  directory
    .change("alice", Change::Groups(Vec::new()))
    .await
    .unwrap();
  assert!(moved.has_changed().unwrap(), "leaving the group ticks");
}
