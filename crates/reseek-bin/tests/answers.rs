//! What other users get from the daemon over soulfind: a search of its shares answered with the
//! files that match and its upload figures, its share listing, a folder's contents and its user
//! info, with the profile set through the API; and what a group's member, a blocked user and a
//! stranger are each told.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

mod support;

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use soulseek_client::soulseek_proto::PeerMessage;
use soulseek_client::soulseek_proto::peer::{QueueDownload, UserInfo};
use soulseek_client::{Config, search};
use support::peer::PeerSide;
use support::scripted::{Scripted, introduced};
use support::soulfind;
use support::{PATIENCE, daemon, daemon_listening, free_port, logged_in, signed_in, until};

#[tokio::test]
async fn another_user_searches_browses_and_asks_the_daemon() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  let album = dir.path().join("Music").join("Abbey Road");
  std::fs::create_dir_all(&album).unwrap();
  std::fs::write(album.join("01 - Come Together.mp3"), "one").unwrap();
  std::fs::write(album.join("02 - Something.mp3"), "two").unwrap();
  let name = soulfind::username("daemon");
  let shared = dir.path().join("Music");
  let daemon = daemon(
    dir.path(),
    &server,
    &name,
    &["--shared", shared.to_str().unwrap(), "--upload-slots", "3"],
  );
  let api = signed_in(&daemon).await;
  let state = until(&api, "logged in with its shares", |s| {
    logged_in(s) && s.shares.files == 2
  })
  .await;

  let other = server
    .login("other", Config::builder().listen_port(free_port()))
    .await;
  let (search, responses) = tokio::time::timeout(PATIENCE, async {
    other
      .client
      .search("abbey -something")
      .scope(search::Scope::Users(vec![name.clone()]))
      .idle_timeout(Duration::from_millis(1500))
      .await
      .unwrap()
      .all()
      .await
  })
  .await
  .expect("the search ends");
  assert_eq!(responses.len(), 1, "{responses:?}");
  let response = &responses[0];
  assert_eq!(response.username, name);
  assert_eq!(response.token, search.token);
  let files: Vec<&str> = response.files.iter().map(|f| f.filename.as_str()).collect();
  assert_eq!(files, ["Music\\Abbey Road\\01 - Come Together.mp3"]);
  assert_eq!(response.files[0].size, 3);
  assert!(response.has_free_upload_slot);
  assert_eq!(response.queue_length, 0);
  assert_eq!(
    response.upload_speed, state.user.statistics.average_speed,
    "the speed the server keeps for us"
  );
  assert!(response.locked_files.is_empty());

  let listing = other.client.users().browse(&name).await.unwrap();
  let directories: Vec<(&str, usize)> = listing
    .directories
    .iter()
    .map(|d| (d.name.as_str(), d.files.len()))
    .collect();
  assert_eq!(directories, [("Music", 0), ("Music\\Abbey Road", 2)]);

  let folder = other
    .client
    .users()
    .folder(&name, "Music\\Abbey Road")
    .await
    .unwrap();
  assert_eq!(folder.len(), 1);
  let names: Vec<&str> = folder[0]
    .files
    .iter()
    .map(|f| f.filename.as_str())
    .collect();
  assert_eq!(names, ["01 - Come Together.mp3", "02 - Something.mp3"]);

  let info = other.client.users().info(&name).await.unwrap();
  assert_eq!(info.description, "A reseek user.");
  assert_eq!(
    (
      info.upload_slots,
      info.queue_length,
      info.has_free_upload_slot
    ),
    (3, 0, true)
  );

  let read = api.profile().await.unwrap().options_revision;
  api
    .set_profile_text("Jazz, mostly.", Some(&read))
    .await
    .unwrap();
  let mut png = Vec::new();
  let square = image::RgbaImage::from_pixel(900, 900, image::Rgba([10, 200, 90, 255]));
  image::ImageEncoder::write_image(
    image::codecs::png::PngEncoder::new(&mut png),
    &square,
    900,
    900,
    image::ExtendedColorType::Rgba8,
  )
  .unwrap();
  api.set_profile_picture(png, "image/png").await.unwrap();
  let sent = api.profile_picture().await.unwrap();
  let info = other.client.users().info(&name).await.unwrap();
  assert_eq!(info.description, "Jazz, mostly.");
  let picture = info.picture.expect("the new picture is sent");
  assert_eq!(picture, sent);
  let decoded = image::load_from_memory(&picture).unwrap();
  assert_eq!((decoded.width(), decoded.height()), (512, 512));

  let metrics = api.metrics().await.unwrap();
  let value = |name: &str| metrics[name].samples.as_ref().unwrap()[0].value;
  assert_eq!(value("reseek_search_incoming_requests_received"), 1.0);
  assert_eq!(value("reseek_search_incoming_responses_sent"), 1.0);
  assert_eq!(value("reseek_browse_requests_received"), 1.0);
  assert_eq!(value("reseek_browse_responses_sent"), 1.0);
}

/// The user info `side` asks for.
async fn asks_info(side: &mut PeerSide) -> UserInfo {
  side.send(&PeerMessage::InfoRequest.encode()).await;
  loop {
    if let PeerMessage::InfoResponse(info) = side.read_peer().await {
      return info;
    }
  }
}

/// Why the daemon refuses `side` the file `filename`.
async fn asks_file(side: &mut PeerSide, filename: &str) -> String {
  let wanted = PeerMessage::QueueDownload(QueueDownload {
    filename: filename.into(),
  });
  side.send(&wanted.encode()).await;
  loop {
    if let PeerMessage::UploadDenied(denied) = side.read_peer().await {
      assert_eq!(denied.filename.as_str(), filename);
      return denied.reason;
    }
  }
}

#[tokio::test]
async fn each_user_is_told_what_their_group_sets() {
  let Some(server) = soulfind::server() else {
    return;
  };
  let dir = tempfile::tempdir().unwrap();
  let shared = dir.path().join("Music");
  std::fs::create_dir_all(&shared).unwrap();
  std::fs::write(shared.join("song.mp3"), "one").unwrap();
  std::fs::write(
    dir.path().join("config.toml"),
    "[soulseek]\ndescription = \"hello {{user}}\"\n\
     [transfers.upload.limits.weekly]\nmegabytes = 1\n\
     [transfers.groups.user_defined.friends.answers]\ndescription = \"hi friend {{user}}\"\n\
     upload_slots = 40\nqueue_length = 12\nfree_slot = \"no\"\nupload_speed = 3\n\
     refusal_reason = \"too big, {{user}}\"\n\
     [transfers.groups.user_defined.closed]\nupload = { slots = \"none\" }\n\
     answers = { refusal_reason = \"closed to {{user}}\" }\n\
     [transfers.groups.blacklisted.answers]\nrefusal_reason = \"no, {{user}}\"\n",
  )
  .unwrap();
  // over the megabytes a week allows
  let big = std::fs::File::create(shared.join("big.mp3")).unwrap();
  big.set_len(2_000_000).unwrap();
  let (name, listen) = (soulfind::username("daemon"), free_port());
  let daemon = daemon_listening(
    dir.path(),
    &server,
    &name,
    listen,
    &["--shared", shared.to_str().unwrap(), "--upload-slots", "3"],
  );
  let api = signed_in(&daemon).await;
  until(&api, "logged in with its shares", |s| {
    logged_in(s) && s.shares.files == 2
  })
  .await;

  let friend = Scripted::start(&server).await;
  let blocked = Scripted::start(&server).await;
  let refused = Scripted::start(&server).await;
  api
    .set_groups(friend.name(), &["friends".to_string()])
    .await
    .unwrap();
  api
    .set_groups(refused.name(), &["closed".to_string()])
    .await
    .unwrap();
  let uploads = serde_json::from_value(serde_json::json!({ "scopes": ["uploads"] })).unwrap();
  api.block(blocked.name(), &uploads).await.unwrap();
  // the peers reach the daemon from the address the server gives for them
  let given = friend.user.client.users().address(friend.name()).await;
  let IpAddr::V4(home) = given.unwrap().ip() else {
    panic!("the server gives IPv4 addresses");
  };
  let from = async |username: &str, ip| introduced(listen, username, ip).await;

  let mut side = from(friend.name(), home).await.unwrap();
  let info = asks_info(&mut side).await;
  assert_eq!(info.description, format!("hi friend {}", friend.name()));
  assert_eq!(
    (
      info.upload_slots,
      info.queue_length,
      info.has_free_upload_slot
    ),
    (40, 12, false)
  );
  assert_eq!(
    asks_file(&mut side, "Music\\big.mp3").await,
    format!("too big, {}", friend.name())
  );
  assert_eq!(
    asks_file(&mut side, "Music\\other.mp3").await,
    "File not shared."
  );

  let mut side = from(refused.name(), home).await.unwrap();
  let info = asks_info(&mut side).await;
  assert_eq!((info.upload_slots, info.has_free_upload_slot), (0, false));
  assert_eq!(
    asks_file(&mut side, "Music\\song.mp3").await,
    format!("closed to {}", refused.name())
  );

  let mut side = from(blocked.name(), home).await.unwrap();
  let info = asks_info(&mut side).await;
  assert_eq!(info.description, format!("hello {}", blocked.name()));
  assert_eq!((info.upload_slots, info.has_free_upload_slot), (0, false));
  assert_eq!(
    asks_file(&mut side, "Music\\song.mp3").await,
    format!("no, {}", blocked.name())
  );

  // macOS answers on 127.0.0.1 alone unless given an alias, so there this check is skipped
  if let Some(mut side) = from(friend.name(), Ipv4Addr::new(127, 0, 0, 2)).await {
    let info = asks_info(&mut side).await;
    assert_eq!(info.description, format!("hello {}", friend.name()));
    assert_eq!((info.upload_slots, info.has_free_upload_slot), (3, true));
    assert_eq!(
      asks_file(&mut side, "Music\\big.mp3").await,
      "Too many megabytes this week"
    );
  }
}
