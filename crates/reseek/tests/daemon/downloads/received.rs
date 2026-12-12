//! Who may send files unasked, as the server tells of them: a buddy is refused a file canceled
//! from them too, a sender nothing is known of is asked about before being refused, one asked
//! about and refused is not put in the directory, and one no group the server decides could let
//! in is refused without asking.

use std::net::IpAddr;

use api_types::transfers::TransferOutcome;
use chrono::Utc;
use reseek::testing::TRUSTED;
use reseek_downloads::NotTaken;
use reseek_shares::testing::eventually;
use reseek_transfer_records::Record;
use soulseek_client::soulseek_proto;

use super::insert;

/// The address the offers in these tests come from.
const HERE: [u8; 4] = [10, 0, 0, 1];

/// A download of `filename` from alice that ended canceled `ago`.
fn canceled(filename: &str, ago: chrono::Duration) -> Record {
  let mut record = Record::download("alice", filename, 3);
  record.complete(TransferOutcome::Cancelled, None).unwrap();
  record.ended_at = Some(Utc::now() - ago);
  record
}

#[tokio::test]
async fn a_buddy_is_refused_a_file_canceled_from_them_too() {
  use soulseek_proto::server::GetPeerAddressResponse;
  use soulseek_proto::{ServerRequest, ServerResponse};

  let config = format!("{TRUSTED}[transfers.download.received]\nfrom = [\"buddies\"]\n");
  let app = reseek::testing::soulseek::app(&config).await;
  // the server reports alice where her offers come from, which confirms her name
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: HERE.into(),
        port: 2234,
        obfuscation: None,
      })]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  app
    .state
    .services
    .users
    .set_buddy("alice", Default::default())
    .await
    .unwrap();
  let mut cleared = canceled("@@s\\canceled.flac", chrono::Duration::hours(3));
  cleared.removed = true;
  insert(&app, &cleared).await;
  let downloads = &app.state.downloads;
  let refused = downloads
    .receive("alice", HERE.into(), "@@s\\canceled.flac", 3)
    .await;
  assert!(matches!(refused, Err(NotTaken::Refused(_))), "{refused:?}");
  let taken = downloads
    .receive("alice", HERE.into(), "@@s\\other.flac", 3)
    .await;
  assert!(taken.is_ok(), "the buddy may send: {taken:?}");
}

#[tokio::test]
async fn a_sender_nothing_is_known_of_yet_is_asked_about_before_being_refused() {
  use soulseek_proto::server::{GetPeerAddressResponse, UserStatus};
  use soulseek_proto::{ServerRequest, ServerResponse, UserPresence};

  let config = format!("{TRUSTED}[transfers.download.received]\nfrom = [\"privileged\"]\n");
  let app = reseek::testing::soulseek::app(&config).await;
  // alice is privileged when asked; as after a restart, nothing was said of her before
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Online,
      is_privileged: true,
    })],
    ServerRequest::GetPeerAddress(asked) => {
      vec![ServerResponse::GetPeerAddress(GetPeerAddressResponse {
        username: asked.username.clone(),
        ip: std::net::Ipv4Addr::LOCALHOST,
        port: 2234,
        obfuscation: None,
      })]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let localhost = IpAddr::from(std::net::Ipv4Addr::LOCALHOST);
  let taken = app
    .state
    .downloads
    .receive("alice", localhost, "@@s\\gift.flac", 3)
    .await;
  assert!(taken.is_ok(), "{taken:?}");
}

#[tokio::test]
async fn a_sender_asked_about_and_refused_is_not_put_in_the_directory() {
  use soulseek_proto::server::UserStatus;
  use soulseek_proto::{ServerRequest, ServerResponse, UserPresence};

  let config = format!("{TRUSTED}[transfers.download.received]\nfrom = [\"privileged\"]\n");
  let app = reseek::testing::soulseek::app(&config).await;
  // bob, whose name is the sender's to pick, is not privileged
  let server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let localhost = IpAddr::from(std::net::Ipv4Addr::LOCALHOST);
  let users = &app.state.users;
  let refused = app
    .state
    .downloads
    .receive("bob", localhost, "@@s\\spam.flac", 3)
    .await;
  assert!(matches!(refused, Err(NotTaken::Refused(_))), "{refused:?}");
  // the writer takes touches in order, so once a row made after them is there, any touch of
  // bob's is written
  users.touch("carol", reseek_users::Touch::Asked).await;
  let service = &app.state.services.users;
  let known =
    |name: &'static str| async move { service.profile(name, false).await.unwrap().user.known };
  eventually("the touch writer never wrote", async || {
    known("carol").await
  })
  .await;
  assert!(!known("bob").await, "the refused sender has a row");
}

#[tokio::test]
async fn a_sender_no_group_the_server_decides_could_let_in_is_refused_without_asking() {
  let config = format!("{TRUSTED}[transfers.download.received]\nfrom = [\"buddies\"]\n");
  let app = reseek::testing::soulseek::app(&config).await;
  let mut server = reseek::testing::soulseek::Server::silent().await;
  server.login(&app).await;
  let localhost = IpAddr::from(std::net::Ipv4Addr::LOCALHOST);
  let refused = app
    .state
    .downloads
    .receive("bob", localhost, "@@s\\spam.flac", 3)
    .await;
  assert!(matches!(refused, Err(NotTaken::Refused(_))), "{refused:?}");
  let asked = server
    .sent_by_now(&app, |request| {
      matches!(request, soulseek_proto::ServerRequest::GetStatus(asked) if asked.username == "bob")
    })
    .await;
  assert!(
    !asked,
    "the server was asked about a sender no answer could let in"
  );
}
