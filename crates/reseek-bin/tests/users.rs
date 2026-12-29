//! Asking about other users over soulfind: browsing one with the progress pushed to the event
//! stream and the last of it at 100 %, their presence, info and statistics, watching them, and
//! the same 404 for a user who is offline and one the configuration blocks.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

mod support;

use soulseek_client::soulseek_proto;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use api_types::live::LiveFrame;
use api_types::users::{UploadPermission, UserPresence};
use futures_util::StreamExt;
use soulseek_client::handler::{BrowseReply, Handler, Peer};
use soulseek_client::{Client, Config};
use soulseek_proto::peer::{BrowseResponse, Directory, File, UserInfo};
use support::soulfind;
use support::{PATIENCE, daemon, free_port, logged_in, signed_in, until};

/// A peer's answers: its info, and its listing when it has one.
struct Answers {
  info: Box<dyn Fn() -> UserInfo + Send + Sync>,
  listing: Option<BrowseResponse>,
}

impl Handler for Answers {
  async fn user_info(&self, _: &Client, _: &Peer) -> Option<UserInfo> {
    Some((self.info)())
  }

  async fn browse(&self, _: &Client, _: &Peer) -> Option<BrowseReply> {
    self.listing.clone().map(BrowseReply::Response)
  }
}

/// A share listing of `folders` folders of 100 files each.
fn listing(folders: usize) -> BrowseResponse {
  BrowseResponse {
    directories: (0..folders)
      .map(|folder| Directory {
        name: format!("@@music\\Artist {folder}\\Album {folder}").into(),
        files: (0..100)
          .map(|track| File {
            code: 1,
            filename: format!("{track:02} Track number {track} of album {folder}.flac").into(),
            size: 30_000_000 + track as u64,
            extension: "flac".into(),
            attributes: Vec::new(),
          })
          .collect(),
      })
      .collect(),
    locked_directories: Vec::new(),
  }
}

#[tokio::test]
async fn looking_up_a_name_nobody_has_keeps_nothing_of_them() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  let name = soulfind::username("daemon");
  let running = daemon(dir.path(), &server, &name, &[]);
  let api = signed_in(&running).await;
  until(&api, "logged in", logged_in).await;
  let options = Config::builder().listen_port(free_port());
  let peer = server.login("peer", options).await;

  let nobody = soulfind::username("nobody");
  let refused = api.user_profile(&nobody, true).await.unwrap_err();
  assert_eq!(refused.status().map(|s| s.as_u16()), Some(404));

  // touches are written in the order they came, so a touch of the name nobody has would be
  // written by the time one of the peer, looked up after it, is
  api.user_profile(&peer.username, true).await.unwrap();
  let started = Instant::now();
  while !api
    .user_profile(&peer.username, false)
    .await
    .unwrap()
    .user
    .known
  {
    assert!(started.elapsed() < PATIENCE, "the peer was never stored");
    tokio::time::sleep(Duration::from_millis(50)).await;
  }
  let profile = api.user_profile(&nobody, false).await.unwrap();
  assert!(!profile.user.known, "stored: {profile:?}");
  let cached = api.user_cache().await.unwrap();
  assert!(cached.iter().all(|u| u.username != nobody), "{cached:?}");
}

#[tokio::test]
async fn a_profile_names_its_picture_by_a_url_that_serves_it_at_once() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  let name = soulfind::username("daemon");
  let running = daemon(dir.path(), &server, &name, &[]);
  let api = signed_in(&running).await;
  until(&api, "logged in", logged_in).await;

  let picture = Arc::new(Mutex::new(b"\x89PNG\r\n\x1a\nfirst".to_vec()));
  let sent = picture.clone();
  let answers = Answers {
    info: Box::new(move || UserInfo {
      description: String::new(),
      picture: Some(sent.lock().unwrap().clone()),
      upload_slots: 1,
      queue_length: 0,
      has_free_upload_slot: true,
      upload_permitted: None,
    }),
    listing: None,
  };
  let options = Config::builder().listen_port(free_port()).handler(answers);
  let peer = server.login("peer", options).await;

  let url = |profile: api_types::users::UserProfile| {
    let info = profile.info.expect("the info was fetched");
    assert!(info.info.has_picture);
    info.info.picture_url.expect("a stored picture has a URL")
  };
  let profile = api.user_profile(&peer.username, true).await.unwrap();
  assert!(
    profile.user.known && profile.user.first_seen_at.is_some(),
    "a first view shows the row it made: {profile:?}"
  );
  let first = url(profile);
  let served = api.user_picture(&peer.username).await.unwrap();
  assert_eq!(&served[..], b"\x89PNG\r\n\x1a\nfirst");
  assert!(
    first.starts_with(&format!("/api/v0/users/{}/picture?v=", peer.username)),
    "{first}"
  );

  *picture.lock().unwrap() = b"\x89PNG\r\n\x1a\nsecond".to_vec();
  let second = url(api.user_profile(&peer.username, true).await.unwrap());
  assert_ne!(first, second, "a new picture is a new URL");
  let served = api.user_picture(&peer.username).await.unwrap();
  assert_eq!(&served[..], b"\x89PNG\r\n\x1a\nsecond");
}

#[tokio::test]
async fn a_first_view_of_an_offline_user_shows_the_row_it_made() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  let name = soulfind::username("daemon");
  let running = daemon(dir.path(), &server, &name, &[]);
  let api = signed_in(&running).await;
  until(&api, "logged in", logged_in).await;
  let options = Config::builder().listen_port(free_port());
  let gone = server.login("gone", options).await;
  gone.client.disconnect_because("gone").await;

  let profile = api.user_profile(&gone.username, true).await.unwrap();
  assert!(profile.user.known, "{profile:?}");
  assert!(profile.user.first_seen_at.is_some(), "{profile:?}");
  assert!(profile.user.statistics.is_some(), "{profile:?}");
  assert_eq!(
    profile.info, None,
    "an offline user says nothing of themselves"
  );
}

#[tokio::test]
async fn a_user_is_browsed_with_progress_asked_about_and_watched() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(
    dir.path().join("config.toml"),
    "[blocking]\nusers = [\"mallory\"]\n",
  )
  .unwrap();
  let name = soulfind::username("daemon");
  let running = daemon(dir.path(), &server, &name, &[]);
  let api = signed_in(&running).await;
  until(&api, "logged in", logged_in).await;

  let answers = Answers {
    info: Box::new(|| UserInfo {
      description: "hello from the peer".into(),
      picture: None,
      upload_slots: 2,
      queue_length: 0,
      has_free_upload_slot: true,
      upload_permitted: Some(1),
    }),
    listing: Some(listing(200)),
  };
  let options = Config::builder().listen_port(free_port()).handler(answers);
  let peer = server.login("peer", options).await;

  let mut stream = api.live(&["users"]).open().await.unwrap();
  let browsed = api.browse(&peer.username).await.unwrap();
  assert_eq!(browsed.directory_count, 200);
  assert_eq!(browsed.directories[0].file_count, 100);
  let mut progress = Vec::new();
  let started = Instant::now();
  while progress
    .last()
    .is_none_or(|p: &api_types::users::BrowseProgress| p.percent_complete < 100.0)
  {
    assert!(
      started.elapsed() < PATIENCE,
      "the browse never reached 100 %"
    );
    let event = tokio::time::timeout(PATIENCE, stream.next())
      .await
      .expect("a frame arrives")
      .unwrap()
      .unwrap();
    if let LiveFrame::UsersBrowseProgress(shown) = event.frame {
      assert_eq!(shown.username, peer.username);
      progress.push(shown);
    }
  }
  assert_eq!(progress[0].bytes_transferred, 0, "the start is pushed");
  let status = api.browse_status(&peer.username).await.unwrap();
  assert_eq!(status.percent_complete, 100.0, "kept a while after the end");
  assert_eq!(status.bytes_remaining, 0);

  let presence = api.user_status(&peer.username).await.unwrap();
  assert_eq!(presence.presence, UserPresence::Online);
  let info = api.user_info(&peer.username).await.unwrap();
  assert_eq!(info.description, "hello from the peer");
  assert_eq!(info.upload_permitted, Some(UploadPermission::Everyone));
  let statistics = api.user_statistics(&peer.username).await.unwrap();
  assert_eq!(statistics.statistics.file_count, 0);

  api.watch(&peer.username).await.unwrap();
  assert_eq!(
    api.watched().await.unwrap(),
    std::slice::from_ref(&peer.username)
  );
  let cached = api.user_cache().await.unwrap();
  let peer_cached = cached.iter().find(|u| u.username == peer.username).unwrap();
  assert_eq!(peer_cached.status.unwrap().presence, UserPresence::Online);
  api.unwatch(&peer.username).await.unwrap();
  assert!(api.watched().await.unwrap().is_empty());

  // the profile says what was learned along the way, once the touches are written
  let started = Instant::now();
  loop {
    let profile = api.user_profile(&peer.username, false).await.unwrap();
    if profile.user.known && profile.info.is_some() && profile.user.statistics.is_some() {
      assert_eq!(profile.info.unwrap().description, "hello from the peer");
      break;
    }
    assert!(started.elapsed() < PATIENCE, "never stored: {profile:?}");
    tokio::time::sleep(Duration::from_millis(50)).await;
  }

  let offline = soulfind::username("ghost");
  for nobody in [offline.as_str(), "mallory"] {
    let refused = api.endpoint(nobody).await.unwrap_err();
    assert_eq!(refused.status().map(|s| s.as_u16()), Some(404), "{nobody}");
    let refused = api.browse(nobody).await.unwrap_err();
    assert!(
      refused
        .to_string()
        .contains(&format!("User {nobody} appears to be offline")),
      "{refused}"
    );
  }
}
