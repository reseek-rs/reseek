//! Watching users through the scripted server: a watch waited for in line, asking whether a
//! user exists, and what a watch leaves behind once answered, failed or forgotten.

use reseek_users::testing;
use soulseek_client::soulseek_proto;
use soulseek_proto::server::{UserStats, UserStatus, WatchUserResponse, WatchedUser};
use soulseek_proto::{ServerRequest, ServerResponse};

/// The server's answer to a watch of `username`, who exists when `exists`.
fn watched(username: &str, exists: bool) -> ServerResponse {
  ServerResponse::WatchUser(WatchUserResponse {
    username: username.into(),
    user: exists.then(|| WatchedUser {
      status: soulseek_proto::UserPresence::Online,
      stats: UserStats::default(),
      country_code: Some(String::new()),
    }),
  })
}

#[tokio::test]
async fn a_watch_given_up_in_line_drops_the_count_it_waited_for() {
  let app = reseek::testing::soulseek::app("").await;
  let users = &app.state.users;
  // erin's watch is answered only when the test says
  let mut server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: soulseek_proto::UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let client = app.state.network.client();
  let mut first = Box::pin(users.watch_again(client, "erin"));
  let mut second = Box::pin(users.watch_again(client, "erin"));
  let asked = |request: &ServerRequest| {
    matches!(request, ServerRequest::WatchUser(asked) if asked.username == "erin").then_some(())
  };
  tokio::select! {
    _ = &mut first => panic!("watched before the server answered"),
    () = server.received(asked) => {}
  }
  // the second gets in line behind the first
  let pending =
    std::future::poll_fn(|cx| std::task::Poll::Ready(second.as_mut().poll(cx).is_pending()));
  assert!(pending.await);
  server.send(vec![watched("erin", true)]);
  first.await.unwrap();
  assert_eq!(
    testing::watch_counts(users).get("erin"),
    Some(&1),
    "counted for the one in line"
  );
  // given up before its turn comes
  drop(second);
  assert!(testing::watch_counts(users).is_empty());
}

#[tokio::test]
async fn asking_whether_a_user_exists_waits_for_their_watch_and_keeps_it() {
  let app = reseek::testing::soulseek::app("").await;
  let users = &app.state.users;
  // erin's first watch is answered only when the test says
  let mut held = false;
  let mut server = reseek::testing::soulseek::Server::start(move |request| match request {
    ServerRequest::WatchUser(asked) if asked.username == "erin" && !held => {
      held = true;
      Vec::new()
    }
    ServerRequest::WatchUser(asked) => vec![watched(&asked.username, true)],
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: soulseek_proto::UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let client = app.state.network.client();
  let mut watching = Box::pin(users.watch_again(client, "erin"));
  let asked = |request: &ServerRequest| {
    matches!(request, ServerRequest::WatchUser(asked) if asked.username == "erin").then_some(())
  };
  tokio::select! {
    _ = &mut watching => panic!("watched before the server answered"),
    () = server.received(asked) => {}
  }
  let mut probing = Box::pin(testing::exists(users, client, "erin"));
  let pending =
    std::future::poll_fn(|cx| std::task::Poll::Ready(probing.as_mut().poll(cx).is_pending()));
  assert!(pending.await, "the probe waits for the watch on its way");
  server.send(vec![watched("erin", true)]);
  watching.await.unwrap();
  assert!(probing.await);
  assert!(users.is_watched("erin"));
  // a user nobody watched is watched only for the question
  assert!(testing::exists(users, client, "frank").await);
  assert!(!users.is_watched("frank"));
  let unwatched = server
    .received(|request| match request {
      ServerRequest::UnwatchUser(asked) => Some(asked.username.clone()),
      _ => None,
    })
    .await;
  assert_eq!(unwatched, "frank", "erin's watch was let go");
}

#[tokio::test]
async fn a_watch_answered_failed_or_forgotten_leaves_nothing_behind() {
  let app = reseek::testing::soulseek::app("").await;
  let users = &app.state.users;
  // dave's watch is answered only when the test says
  let mut server = reseek::testing::soulseek::Server::start(|request| match request {
    ServerRequest::WatchUser(asked) if asked.username != "dave" => {
      vec![watched(&asked.username, asked.username != "nobody")]
    }
    ServerRequest::GetStatus(asked) => vec![ServerResponse::GetStatus(UserStatus {
      username: asked.username.clone(),
      presence: soulseek_proto::UserPresence::Online,
      is_privileged: false,
    })],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let client = app.state.network.client();
  let asking = || testing::watches_asked(users);
  users.watch(client, "alice").await;
  assert!(users.is_watched("alice"));
  assert!(users.try_watch(client, "nobody").await.is_err());
  // the second waits for the first's turn and takes its watch
  let (first, second) = tokio::join!(
    users.watch_again(client, "erin"),
    users.watch_again(client, "erin")
  );
  first.unwrap();
  second.unwrap();
  assert!(testing::watch_counts(users).is_empty());
  // a forget with no watch on its way marks nothing
  app
    .state
    .services
    .users
    .set_notes("carol", "kind".into())
    .await
    .unwrap();
  app
    .state
    .services
    .users
    .remove("carol", false)
    .await
    .unwrap();
  assert_eq!(asking(), 0);

  app
    .state
    .services
    .users
    .set_notes("dave", "kind".into())
    .await
    .unwrap();
  let watching = users.try_watch(client, "dave");
  let forgetting = async {
    let asked = |request: &ServerRequest| {
      matches!(request, ServerRequest::WatchUser(asked) if asked.username == "dave").then_some(())
    };
    server.received(asked).await;
    assert_eq!(asking(), 1, "the watch on its way");
    app
      .state
      .services
      .users
      .remove("dave", false)
      .await
      .unwrap();
    server.send(vec![watched("dave", true)]);
  };
  let (watched, ()) = tokio::join!(watching, forgetting);
  watched.unwrap();
  assert!(
    !users.is_watched("dave"),
    "forgotten while it was asked for"
  );
  assert_eq!(asking(), 0);
  assert!(testing::watch_counts(users).is_empty());
}
