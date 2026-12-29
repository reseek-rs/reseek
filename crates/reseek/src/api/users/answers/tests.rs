//! What groups are told, through the routes: the settings as they are written, and a group's
//! picture, which round trips through the file or an override, goes with the group whatever it is
//! named, and stays as it is when an upload is refused.

use std::path::Path;

use axum::body::Body;
use image::Rgba;
use reseek_config::Slots;
use reseek_peers::profile::MAX_UPLOAD;
use reseek_peers::testing::png;
use reseek_shares::testing::eventually;
use serde_json::{Value, json};

use crate::testing::{Answer, TRUSTED, TestApp, app, request, with};

const BLUE: Rgba<u8> = Rgba([20, 120, 220, 255]);
const RED: Rgba<u8> = Rgba([220, 20, 20, 255]);

/// Loopback is a trusted administrator, and changes are allowed.
const CONFIG: &str =
  "remote_configuration = true\n[web.authentication]\ntrusted_networks = [\"127.0.0.0/8\"]\n";

fn with_groups(groups: &str) -> String {
  format!("{CONFIG}{groups}")
}

fn put(group: &str, bytes: Vec<u8>, content_type: &str) -> axum::http::Request<Body> {
  let mut put = request("PUT", &format!("/api/v0/groups/{group}/picture"), None);
  *put.body_mut() = Body::from(bytes);
  with(put, "content-type", content_type)
}

async fn upload(app: &TestApp, group: &str, color: Rgba<u8>) {
  let answer = app.send(put(group, png(64, 32, color), "image/png")).await;
  assert_eq!(answer.status, 204, "{group}: {:?}", answer.body);
}

async fn remove(app: &TestApp, group: &str) -> Answer {
  let path = format!("/api/v0/groups/{group}/picture");
  app.send(request("DELETE", &path, None)).await
}

async fn answers(app: &TestApp, group: &str) -> Value {
  let path = format!("/api/v0/groups/{group}/answers");
  let answer = app.send(request("GET", &path, None)).await;
  assert_eq!(answer.status, 200, "{group}: {:?}", answer.body);
  answer.json()
}

/// The picture `group` is sent, by the URL its answers give.
async fn picture(app: &TestApp, group: &str) -> Vec<u8> {
  let answers = answers(app, group).await;
  let url = answers["picture"]["url"].as_str().unwrap();
  let answer = app.send(request("GET", url, None)).await;
  assert_eq!(answer.status, 200, "{url}");
  assert_eq!(answer.headers["content-type"], "image/jpeg");
  answer.body.to_vec()
}

/// How many pictures of groups are kept.
fn kept(app: &TestApp) -> usize {
  let directory = app.state.paths.data.join("profile/groups");
  std::fs::read_dir(directory).map_or(0, Iterator::count)
}

fn config_of(app: &TestApp) -> String {
  std::fs::read_to_string(app.dir.path().join("config.toml")).unwrap()
}

#[tokio::test]
async fn what_a_group_sets_is_told_apart_from_what_it_leaves() {
  let app = app(
    &with_groups(
      "[transfers.groups.friends.answers]\ndescription = \"\"\npicture = \"\"\n\
       upload_slots = 40\nqueue_length = \"real\"\nfree_slot = \"no\"\n",
    ),
    &[],
  )
  .await;
  assert_eq!(
    answers(&app, "friends").await,
    json!({
      "description": "", "picture": { "kind": "none" }, "uploadSlots": 40,
      "queueLength": "real", "freeSlot": "no", "uploadSpeed": null, "queuePlace": null,
      "refusalReason": null,
    })
  );
  for group in ["default", "nobody"] {
    let path = format!("/api/v0/groups/{group}/answers");
    assert_eq!(app.send(request("GET", &path, None)).await.status, 404);
    let refused = app
      .send(put(group, png(8, 8, BLUE), "image/png"))
      .await
      .status;
    assert_eq!(refused, 404, "{group}");
    assert_eq!(remove(&app, group).await.status, 404, "{group}");
  }
  assert_eq!(kept(&app), 0);
}

#[tokio::test]
async fn each_groups_picture_round_trips_and_leaves_the_rest_of_the_group() {
  let app = app(
    &with_groups(
      "[transfers.groups.friends]\nupload = { slots = 3 }\n\
       answers = { description = \"hi\" }\n[transfers.groups.others]\n",
    ),
    &[],
  )
  .await;
  for group in ["friends", "buddies", "privileged"] {
    upload(&app, group, BLUE).await;
    let blue = picture(&app, group).await;
    upload(&app, group, RED).await;
    assert_ne!(picture(&app, group).await, blue, "{group}");
    assert_eq!(kept(&app), 1, "{group}: the replaced one is removed");
    assert_eq!(remove(&app, group).await.status, 204);
    assert_eq!(answers(&app, group).await["picture"], json!(null));
    assert_eq!(kept(&app), 0, "{group}");
  }
  let groups = &app.state.config.current().values.transfers.groups;
  let friends = &groups["friends"];
  assert_eq!(friends.answers.description.as_deref(), Some("hi"));
  assert_eq!(friends.upload.slots, Some(Slots::from(3)));
  assert!(groups.contains_key("others"));
  app.state.config.reload().await.unwrap();
}

#[tokio::test]
async fn a_picture_two_groups_share_stays_until_neither_is_sent_it() {
  let app = app(CONFIG, &[]).await;
  upload(&app, "buddies", BLUE).await;
  upload(&app, "leechers", BLUE).await;
  assert_eq!(kept(&app), 1, "the same picture is kept once");
  assert_eq!(remove(&app, "buddies").await.status, 204);
  assert!(!picture(&app, "leechers").await.is_empty());
  assert_eq!(remove(&app, "leechers").await.status, 204);
  assert_eq!(kept(&app), 0);
}

/// Writes the options of `change` into the configuration file, as the settings pages do.
async fn set(app: &TestApp, change: Value) {
  let revision = app.state.config.current().files[0].revision.clone();
  let body = json!({ "set": change, "revision": revision });
  let answer = app
    .send(request("PATCH", "/api/v0/options/file", Some(body)))
    .await;
  assert_eq!(answer.status, 200, "{:?}", answer.body);
}

/// The groups as the settings read them, after `change`.
fn groups_with(app: &TestApp, change: impl FnOnce(&mut Value)) -> Value {
  let mut groups = app.state.config.current().tree()["transfers"]["groups"].clone();
  change(&mut groups);
  groups
}

#[tokio::test]
async fn an_options_write_that_leaves_a_picture_unnamed_removes_it() {
  let app = app(
    &with_groups("[transfers.groups.friends]\n[transfers.groups.others]\n"),
    &[],
  )
  .await;
  upload(&app, "friends", BLUE).await;
  upload(&app, "others", BLUE).await;
  upload(&app, "buddies", RED).await;
  assert_eq!(kept(&app), 2);
  // set to none
  set(
    &app,
    json!({ "transfers.groups": groups_with(&app, |groups| {
      groups["buddies"]["answers"]["picture"] = json!("");
    }) }),
  )
  .await;
  eventually("the red one is removed", async || kept(&app) == 1).await;

  // the group dropped, once with another group still sent its picture
  upload(&app, "buddies", RED).await;
  let one_left = groups_with(&app, |groups| {
    groups["buddies"]["answers"]["picture"] = json!("");
    groups.as_object_mut().unwrap().remove("friends");
  });
  set(&app, json!({ "transfers.groups": one_left })).await;
  eventually("the red one is removed again", async || kept(&app) == 1).await;
  assert!(!picture(&app, "others").await.is_empty());
  let none_left = groups_with(&app, |groups| {
    groups.as_object_mut().unwrap().remove("others");
  });
  set(&app, json!({ "transfers.groups": none_left })).await;
  eventually("the blue one is removed", async || kept(&app) == 0).await;
}

#[tokio::test]
async fn a_picture_left_unnamed_while_stopped_is_removed_at_the_start() {
  let app = app(CONFIG, &[]).await;
  upload(&app, "buddies", BLUE).await;
  std::fs::write(app.dir.path().join("config.toml"), CONFIG).unwrap();
  let app = app.restarted(&[]).await;
  eventually("it is removed", async || kept(&app) == 0).await;
}

#[tokio::test]
async fn a_picture_a_later_file_sets_over_stays() {
  let app = app(CONFIG, &[]).await;
  upload(&app, "buddies", BLUE).await;
  let blue = picture(&app, "buddies").await;
  let later = app.dir.path().join("config.d");
  std::fs::create_dir_all(&later).unwrap();
  let later = later.join("10-buddies.toml");
  std::fs::write(
    &later,
    "[transfers.groups.buddies.answers]\npicture = \"\"\n",
  )
  .unwrap();
  let app = app.restarted(&[]).await;
  assert_eq!(
    answers(&app, "buddies").await["picture"],
    json!({ "kind": "none" })
  );
  // an upload removes what is unnamed before it answers
  upload(&app, "leechers", RED).await;
  assert_eq!(kept(&app), 2);
  std::fs::remove_file(later).unwrap();
  let app = app.restarted(&[]).await;
  assert_eq!(picture(&app, "buddies").await, blue);
}

#[tokio::test]
async fn a_picture_the_owner_keeps_elsewhere_is_never_removed() {
  let files = tempfile::tempdir().unwrap();
  let own = files.path().join("mine.png");
  std::fs::write(&own, png(8, 8, BLUE)).unwrap();
  let app = app(
    &with_groups(&format!(
      "[transfers.groups.buddies.answers]\npicture = '{}'\n",
      own.display()
    )),
    &[],
  )
  .await;
  upload(&app, "buddies", RED).await;
  assert!(own.exists());
  assert!(!config_of(&app).contains("mine.png"));
}

#[tokio::test]
async fn an_override_over_the_file_leaves_the_picture_the_file_names() {
  let app = app(CONFIG, &[]).await;
  upload(&app, "buddies", BLUE).await;
  let blue = picture(&app, "buddies").await;
  let app = app
    .restarted(&[("RESEEK_CONFIG_MANAGED_BY", "nixos")])
    .await;
  upload(&app, "buddies", RED).await;
  assert_ne!(picture(&app, "buddies").await, blue);
  assert_eq!(kept(&app), 2, "the file still names the first");
  upload(&app, "buddies", BLUE).await;
  upload(&app, "buddies", RED).await;
  assert_eq!(kept(&app), 2, "still, once an override named it too");
  assert_eq!(remove(&app, "buddies").await.status, 204);
  assert_eq!(answers(&app, "buddies").await["picture"], json!(null));
  assert_eq!(kept(&app), 1, "the file names it under the override");
  let app = app.restarted(&[]).await;
  let override_removed = json!({ "unset": ["transfers.groups"] });
  let patched = app
    .send(request("PATCH", "/api/v0/options", Some(override_removed)))
    .await;
  assert_eq!(patched.status, 200, "{:?}", patched.body);
  assert_eq!(picture(&app, "buddies").await, blue, "the file's again");
}

#[tokio::test]
async fn an_override_removes_the_pictures_only_it_named() {
  let app = app(
    &with_groups("[transfers.groups.friends]\n[transfers.groups.others]\n"),
    &[],
  )
  .await;
  upload(&app, "friends", BLUE).await;
  let blue = picture(&app, "friends").await;
  let app = app
    .restarted(&[("RESEEK_CONFIG_MANAGED_BY", "nixos")])
    .await;
  upload(&app, "others", RED).await;
  assert_eq!(kept(&app), 2);
  assert_eq!(remove(&app, "others").await.status, 204);
  assert_eq!(kept(&app), 1, "no file named the removed one");
  assert_eq!(remove(&app, "friends").await.status, 204);
  assert_eq!(kept(&app), 1, "the file names it under the override");

  upload(&app, "leechers", BLUE).await;
  assert_eq!(remove(&app, "leechers").await.status, 204);
  assert_eq!(kept(&app), 1, "still, once another group was sent it");
  let override_removed = json!({ "unset": ["transfers.groups"] });
  let patched = app
    .send(request("PATCH", "/api/v0/options", Some(override_removed)))
    .await;
  assert_eq!(patched.status, 200, "{:?}", patched.body);
  assert_eq!(picture(&app, "friends").await, blue, "the file's again");
}

#[tokio::test]
async fn an_upload_that_is_refused_changes_no_picture() {
  let app = app(
    &with_groups(
      "[web.authentication.api_keys.robot]\nkey = \"robot-key-0123456789\"\n\
       role = \"administrator\"\n",
    ),
    &[],
  )
  .await;
  upload(&app, "buddies", BLUE).await;
  let before = picture(&app, "buddies").await;
  for (bytes, content_type, status) in [
    (png(8, 8, RED), "image/svg+xml", 415),
    (vec![0; MAX_UPLOAD + 1], "image/jpeg", 413),
    (b"not a picture".to_vec(), "image/png", 400),
  ] {
    let answer = app.send(put("buddies", bytes, content_type)).await;
    assert_eq!(answer.status, status, "{content_type}");
  }
  let keyed = with(
    put("buddies", png(8, 8, RED), "image/png"),
    "x-api-key",
    "robot-key-0123456789",
  );
  let by_key = app.send_from("192.0.2.1:1", keyed).await;
  assert_eq!(by_key.status, 403, "a stored key changes no file");
  assert_eq!(picture(&app, "buddies").await, before);
  assert_eq!(kept(&app), 1);

  let closed = crate::testing::app(&format!("remote_configuration = false\n{TRUSTED}"), &[]).await;
  let refused = closed.send(put("buddies", png(8, 8, RED), "image/png"));
  assert_eq!(refused.await.status, 403);
  assert_eq!(remove(&closed, "buddies").await.status, 403);
  assert_eq!(kept(&closed), 0);
}

#[tokio::test]
async fn a_picture_that_cannot_be_read_has_no_url() {
  let app = app(CONFIG, &[]).await;
  upload(&app, "buddies", BLUE).await;
  let options = app.state.config.current();
  let answers_set = &options.values.transfers.groups["buddies"].answers;
  let Some(reseek_config::GroupPicture::File(path)) = &answers_set.picture else {
    panic!("no file is named");
  };
  let path: &Path = path;
  std::fs::remove_file(path).unwrap();
  let told = answers(&app, "buddies").await;
  assert_eq!(told["picture"], json!({ "kind": "file", "url": null }));
  let gone = app
    .send(request("GET", "/api/v0/groups/buddies/picture", None))
    .await;
  assert_eq!(gone.status, 404);
}
