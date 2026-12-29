//! Joining, leaving and reading again the rooms we are in, and the room list, against the
//! in-memory daemon and a scripted server.

use soulseek_client::soulseek_proto;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use std::time::Duration;

use api_types::messaging::rooms::HistoryGapReason;
use reseek::testing::soulseek::{self, Server, US, member};
use reseek::testing::{TRUSTED, TestApp, app};
use reseek_messaging::testing;
use reseek_shares::testing::{PATIENCE, eventually};
use serde_json::{Value, json};
use soulseek_proto::RoomType;
use soulseek_proto::server::{
  CannotJoinRoom, JoinRoomRequest, LeaveRoom, PrivateRoomData, PrivateRoomRemoved, RoomData,
  RoomList, RoomTicker, RoomTickers,
};
use soulseek_proto::{ServerRequest, ServerResponse};

/// The server's answer that lets us into the room `join` asks for, where alice is.
fn let_in(join: &JoinRoomRequest) -> ServerResponse {
  ServerResponse::JoinRoom(RoomData {
    name: join.room.clone(),
    users: vec![member(US), member("alice")],
    private: None,
  })
}

fn joins(room: &'static str) -> impl Fn(&ServerRequest) -> Option<()> {
  move |request| matches!(request, ServerRequest::JoinRoom(join) if join.room == room).then_some(())
}

/// Joins `room` through the API once the server took the request.
async fn join(app: &TestApp, server: &mut Server, room: &'static str) -> Value {
  let request = Some(json!({ "name": room }));
  let (status, joined) = app.call("POST", "/api/v0/rooms/joined", request).await;
  assert_eq!(status, 201, "{joined}");
  server.received(joins(room)).await;
  joined
}

/// The names `GET /rooms/joined` lists.
async fn listed(app: &TestApp) -> Vec<String> {
  let (status, rooms) = app.call("GET", "/api/v0/rooms/joined", None).await;
  assert_eq!(status, 200);
  let rooms = rooms.as_array().unwrap().iter();
  rooms
    .map(|room| room["name"].as_str().unwrap().to_string())
    .collect()
}

/// A daemon in the room `lobby` whose session was lost and that logged in again to a server
/// that does not answer its join of the room, which is on its way.
async fn back_without_the_room() -> (TestApp, Server) {
  let app = soulseek::app(TRUSTED).await;
  let answering = Arc::new(AtomicBool::new(true));
  let answers = answering.clone();
  let mut server = Server::start(move |request| match request {
    ServerRequest::JoinRoom(join) if answers.load(Ordering::SeqCst) => vec![let_in(join)],
    ServerRequest::LeaveRoom(leave) => vec![ServerResponse::LeaveRoom(leave.clone())],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  join(&app, &mut server, "lobby").await;
  answering.store(false, Ordering::SeqCst);
  server.drop_session(&app).await;
  server.login(&app).await;
  server.received(joins("lobby")).await;
  (app, server)
}

#[tokio::test]
async fn a_room_we_are_in_is_joined_again_with_the_room_as_it_is() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::start(|request| match request {
    ServerRequest::JoinRoom(join) => vec![let_in(join)],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  join(&app, &mut server, "lobby").await;
  let request = Some(json!({ "name": "lobby" }));
  let (status, again) = app.call("POST", "/api/v0/rooms/joined", request).await;
  assert_eq!(status, 200, "{again}");
  assert_eq!(again["name"], "lobby");
  assert_eq!(again["users"].as_array().unwrap().len(), 2, "{again}");
}

#[tokio::test]
async fn a_room_name_the_server_would_not_take_is_refused_before_it_is_asked() {
  let app = app(TRUSTED, &[]).await;
  let request = Some(json!({ "name": "two  spaces" }));
  let (status, refused) = app.call("POST", "/api/v0/rooms/joined", request).await;
  assert_eq!(status, 400, "{refused}");
  let error = refused["error"].as_str().unwrap();
  assert!(error.starts_with("Invalid room name: "), "{error}");
}

#[tokio::test]
async fn a_room_the_server_puts_us_in_after_its_join_gave_up_is_left() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  // the answer to a join that no longer waits for it
  server.send(vec![ServerResponse::JoinRoom(RoomData {
    name: "late".into(),
    users: Vec::new(),
    private: None,
  })]);
  let leaves = |request: &ServerRequest| {
    matches!(request, ServerRequest::LeaveRoom(leave) if leave.room == "late").then_some(())
  };
  server.received(leaves).await;
  assert_eq!(standing(&app, "late").await, None);
}

#[tokio::test]
async fn a_message_to_a_room_not_joined_again_since_the_reconnect_is_refused() {
  let (app, _server) = back_without_the_room().await;
  let said = Some(json!({ "message": "hello" }));
  let (status, _) = app
    .call("POST", "/api/v0/rooms/joined/lobby/messages", said)
    .await;
  assert!(app.state.network.client().state().is_logged_in());
  assert_ne!(status, 201, "the server has us in no room to say it in");
}

/// What `GET /rooms/joined` says of `room`: whether it is listed and whether it is refused.
async fn standing(app: &TestApp, room: &str) -> Option<bool> {
  let (status, rooms) = app.call("GET", "/api/v0/rooms/joined", None).await;
  assert_eq!(status, 200);
  let rooms = rooms.as_array().unwrap();
  let listed = rooms.iter().find(|listed| listed["name"] == room)?;
  Some(listed["refused"].as_bool().unwrap())
}

/// A daemon in the room `lobby` whose session was lost and that logged in again to a server
/// that refuses joins while the flag returned is set, as it is now.
async fn refused_after_a_reconnect() -> (TestApp, Server, Arc<AtomicBool>) {
  let app = soulseek::app(TRUSTED).await;
  let refusing = Arc::new(AtomicBool::new(false));
  let refuses = refusing.clone();
  let mut server = Server::start(move |request| match request {
    ServerRequest::JoinRoom(join) if refuses.load(Ordering::SeqCst) => {
      vec![ServerResponse::CannotJoinRoom(CannotJoinRoom {
        room: join.room.clone(),
      })]
    }
    ServerRequest::JoinRoom(join) => vec![let_in(join)],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  join(&app, &mut server, "lobby").await;
  refusing.store(true, Ordering::SeqCst);
  server.drop_session(&app).await;
  server.login(&app).await;
  (app, server, refusing)
}

#[tokio::test]
async fn a_room_refused_after_a_reconnect_stays_listed_until_the_user_joins_it() {
  let (app, mut server, refusing) = refused_after_a_reconnect().await;
  server.received(joins("lobby")).await;
  eventually("the room refused was not kept", async || {
    standing(&app, "lobby").await == Some(false)
  })
  .await;
  assert_eq!(app.state.state.current().rooms, Vec::<String>::new());
  let (status, _) = app
    .call("GET", "/api/v0/rooms/joined/lobby/messages", None)
    .await;
  assert_eq!(status, 200, "its history stays readable");

  // the user joins it again
  refusing.store(false, Ordering::SeqCst);
  join(&app, &mut server, "lobby").await;
  assert_eq!(standing(&app, "lobby").await, Some(false));
  assert_eq!(app.state.state.current().rooms, ["lobby"]);
}

/// The kind of room each join of `room` asks for.
fn joins_as(room: &'static str) -> impl Fn(&ServerRequest) -> Option<RoomType> {
  move |request| match request {
    ServerRequest::JoinRoom(join) if join.room == room => Some(join.room_type),
    _ => None,
  }
}

/// The server's refusal of the join `join` asks for.
fn refuse(join: &JoinRoomRequest) -> ServerResponse {
  ServerResponse::CannotJoinRoom(CannotJoinRoom {
    room: join.room.clone(),
  })
}

#[tokio::test]
async fn a_private_room_is_joined_as_private_after_a_start_and_a_refusal_leaves_it_not_joined() {
  let app = soulseek::app(TRUSTED).await;
  // an earlier run was let into the private room club through the UI
  testing::joined_before(&app.state.messaging, "club", true).await;
  // someone else's private room of that name by now
  let mut server = Server::start(|request| match request {
    ServerRequest::JoinRoom(join) => vec![refuse(join)],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let asked = server.received(joins_as("club")).await;
  assert_eq!(asked, RoomType::Private, "joined as it was last joined");
  eventually("the room refused was not kept", async || {
    standing(&app, "club").await.is_some()
  })
  .await;
  // the Join button asks for the room as the UI knows it, a public one
  let request = Some(json!({ "name": "club" }));
  let (status, _) = app.call("POST", "/api/v0/rooms/joined", request).await;
  assert_eq!(status, 403);
  assert_eq!(server.received(joins_as("club")).await, RoomType::Private);
  assert_eq!(
    standing(&app, "club").await,
    Some(false),
    "listed, not joined"
  );
  assert_eq!(app.state.state.current().rooms, Vec::<String>::new());
}

#[tokio::test]
async fn a_room_is_joined_again_as_the_server_last_let_us_in() {
  let app = soulseek::app(TRUSTED).await;
  let private = Arc::new(AtomicBool::new(true));
  let answers = private.clone();
  let mut server = Server::start(move |request| match request {
    ServerRequest::JoinRoom(join) => {
      let mut data = RoomData {
        name: join.room.clone(),
        users: vec![member(US), member("alice")],
        private: None,
      };
      if answers.load(Ordering::SeqCst) {
        data.private = Some(PrivateRoomData {
          owner: "alice".into(),
          operators: Vec::new(),
        });
      }
      vec![ServerResponse::JoinRoom(data)]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  // asked for as public, let in as alice's private room
  join(&app, &mut server, "club").await;
  // she gave it up since, and the server lets us in as a public room
  private.store(false, Ordering::SeqCst);
  server.drop_session(&app).await;
  server.login(&app).await;
  assert_eq!(server.received(joins_as("club")).await, RoomType::Private);
  server.drop_session(&app).await;
  server.login(&app).await;
  assert_eq!(server.received(joins_as("club")).await, RoomType::Public);
}

#[tokio::test]
async fn the_rooms_are_joined_again_after_client_events_were_lost() {
  let app = soulseek::app(TRUSTED).await;
  // who is in lobby besides us, and their tickers
  let here = Arc::new(std::sync::Mutex::new(vec!["alice"]));
  let present = here.clone();
  let mut server = Server::start(move |request| match request {
    ServerRequest::JoinRoom(join) => {
      let here = present.lock().unwrap().clone();
      let mut users = vec![member(US)];
      users.extend(here.iter().map(|name| member(name)));
      let tickers = here
        .iter()
        .map(|name| RoomTicker {
          username: name.to_string(),
          message: format!("{name} here"),
        })
        .collect();
      vec![
        ServerResponse::JoinRoom(RoomData {
          name: join.room.clone(),
          users,
          private: None,
        }),
        ServerResponse::RoomTickers(RoomTickers {
          room: join.room.clone(),
          tickers,
        }),
      ]
    }
    ServerRequest::LeaveRoom(leave) => vec![ServerResponse::LeaveRoom(leave.clone())],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  join(&app, &mut server, "lobby").await;
  // alice left and bob came, which the events lost said
  *here.lock().unwrap() = vec!["bob"];
  let messaging = &app.state.messaging;
  messaging.missed().await;
  let leaves = |request: &ServerRequest| {
    matches!(request, ServerRequest::LeaveRoom(leave) if leave.room == "lobby").then_some(())
  };
  server.received(leaves).await;
  server.received(joins("lobby")).await;
  let joined_at = chrono::Utc::now();
  eventually("the room was not read again", async || {
    let Ok(room) = app.state.services.messaging.room("lobby").await else {
      return false;
    };
    let users: Vec<String> = room.users.into_iter().map(|u| u.username).collect();
    let tickers: Vec<String> = room.tickers.into_iter().map(|t| t.ticker).collect();
    users == ["bob", US] && tickers == ["bob here"]
  })
  .await;
  // the gap says why, and lasts until the room was ours again
  let gap = tokio::time::timeout(PATIENCE, async {
    loop {
      let gaps = testing::history_gaps(messaging).await;
      if let Some(gap) = gaps.last().filter(|gap| gap.ended_at > Some(joined_at)) {
        break *gap;
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await
  .expect("the gap does not reach past the join");
  assert_eq!(gap.reason, HistoryGapReason::FellBehind);
  assert_eq!(app.state.state.current().rooms, ["lobby"]);
}

/// What the server does with the joins and leaves of each room, as a test sets it.
#[derive(Default)]
struct Rooms {
  /// rooms whose joins go unanswered
  joins_held: Vec<&'static str>,
  /// rooms whose leaves go unanswered
  leaves_held: Vec<&'static str>,
  /// rooms whose joins are refused
  refused: Vec<&'static str>,
}

/// A daemon logged in and in `rooms`, on a server that lets us into a room and answers its
/// leave unless the [`Rooms`] returned says otherwise.
async fn in_rooms(rooms: &[&'static str]) -> (TestApp, Server, Arc<std::sync::Mutex<Rooms>>) {
  let app = soulseek::app(TRUSTED).await;
  let script = Arc::new(std::sync::Mutex::new(Rooms::default()));
  let says = script.clone();
  let mut server = Server::start(move |request| {
    let says = says.lock().unwrap();
    match request {
      ServerRequest::JoinRoom(join) if says.refused.contains(&join.room.as_str()) => {
        vec![refuse(join)]
      }
      ServerRequest::JoinRoom(join) if says.joins_held.contains(&join.room.as_str()) => Vec::new(),
      ServerRequest::JoinRoom(join) => vec![let_in(join)],
      ServerRequest::LeaveRoom(leave) if says.leaves_held.contains(&leave.room.as_str()) => {
        Vec::new()
      }
      ServerRequest::LeaveRoom(leave) => vec![ServerResponse::LeaveRoom(leave.clone())],
      _ => Vec::new(),
    }
  })
  .await;
  server.login(&app).await;
  for room in rooms {
    join(&app, &mut server, room).await;
  }
  (app, server, script)
}

fn leaves(room: &'static str) -> impl Fn(&ServerRequest) -> Option<()> {
  move |request| {
    matches!(request, ServerRequest::LeaveRoom(leave) if leave.room == room).then_some(())
  }
}

#[tokio::test]
async fn a_loss_during_a_read_adds_to_it_and_each_room_is_read_once_after_the_last_loss() {
  let (app, mut server, _script) = in_rooms(&["a", "b", "c"]).await;
  let messaging = &app.state.messaging;
  // the read waits for b's turn, after a was read
  let turn = testing::room_turn(messaging, "b").await;
  messaging.missed().await;
  server.received(joins("a")).await;
  eventually("the read never got to b", async || !turn.alone()).await;
  // more is lost meanwhile: a was read before it, and b and c are read after it
  messaging.missed().await;
  eventually("the second loss was never marked", async || {
    testing::history_gaps(messaging).await.len() >= 2
  })
  .await;
  drop(turn);
  let touched = |request: &ServerRequest| match request {
    ServerRequest::JoinRoom(join) => Some(format!("join {}", join.room)),
    ServerRequest::LeaveRoom(leave) => Some(format!("leave {}", leave.room)),
    _ => None,
  };
  let mut read = Vec::new();
  for _ in 0..6 {
    read.push(server.received(touched).await);
  }
  assert_eq!(
    read,
    [
      "leave b", "join b", "leave c", "join c", "leave a", "join a"
    ]
  );
  // the pass ends its gap once no room is owed a read, and a loss after that reads each
  // room once more, in order
  let read_at = chrono::Utc::now();
  eventually("the read never ended", async || {
    let gaps = testing::history_gaps(messaging).await;
    gaps.last().is_some_and(|gap| gap.ended_at > Some(read_at))
  })
  .await;
  messaging.missed().await;
  let mut next = Vec::new();
  for _ in 0..6 {
    next.push(server.received(touched).await);
  }
  assert_eq!(
    next,
    [
      "leave a", "join a", "leave b", "join b", "leave c", "join c"
    ],
    "a room was read more than once after the last loss"
  );
}

#[tokio::test]
async fn a_room_left_while_the_logins_joins_wait_is_not_joined_by_them() {
  let (app, mut server, script) = in_rooms(&["a", "b", "c"]).await;
  script.lock().unwrap().joins_held.push("a");
  server.drop_session(&app).await;
  server.login(&app).await;
  server.received(joins("a")).await;
  let (status, _) = app.call("DELETE", "/api/v0/rooms/joined/b", None).await;
  assert_eq!(status, 204);
  let answer = JoinRoomRequest {
    room: "a".into(),
    room_type: RoomType::Public,
  };
  server.send(vec![let_in(&answer)]);
  // the login joins the rooms one after another
  let next = server
    .received(|request| match request {
      ServerRequest::JoinRoom(join) if join.room != "a" => Some(join.room.clone()),
      _ => None,
    })
    .await;
  assert_eq!(next, "c", "the login joined the room left meanwhile");
  eventually("the login never joined c", async || {
    listed(&app).await == ["a", "c"]
  })
  .await;
}

#[tokio::test]
async fn a_room_dropped_while_its_leave_is_answered_is_not_joined_again() {
  let (app, mut server, script) = in_rooms(&["club", "lobby"]).await;
  script.lock().unwrap().leaves_held.push("club");
  app.state.messaging.missed().await;
  server.received(leaves("club")).await;
  // we are taken out of the private room meanwhile
  server.send(vec![ServerResponse::PrivateRoomRemoved(
    PrivateRoomRemoved {
      room: "club".into(),
    },
  )]);
  eventually("the room was never dropped", async || {
    standing(&app, "club").await.is_none()
  })
  .await;
  server.send(vec![ServerResponse::LeaveRoom(LeaveRoom {
    room: "club".into(),
  })]);
  // the rooms are read one after another
  let next = server
    .received(|request| match request {
      ServerRequest::JoinRoom(join) if join.room == "club" => Some("join club"),
      ServerRequest::LeaveRoom(leave) if leave.room == "lobby" => Some("leave lobby"),
      _ => None,
    })
    .await;
  assert_eq!(next, "leave lobby", "joined again after it was dropped");
  assert_eq!(standing(&app, "club").await, None);
}

#[tokio::test]
async fn a_read_cut_short_by_the_sessions_end_is_left_to_the_next_login() {
  let (app, mut server, script) = in_rooms(&["lobby"]).await;
  script.lock().unwrap().joins_held.push("lobby");
  app.state.messaging.missed().await;
  server.received(joins("lobby")).await;
  server.drop_session(&app).await;
  server.login(&app).await;
  // the login's join waits for the room's turn, which the read holds until it ends
  server.received(joins("lobby")).await;
  assert_eq!(
    standing(&app, "lobby").await,
    Some(false),
    "not shown refused"
  );
}

#[tokio::test]
async fn a_room_refused_when_it_is_read_again_is_shown_refused() {
  let (app, _server, script) = in_rooms(&["lobby"]).await;
  script.lock().unwrap().refused.push("lobby");
  app.state.messaging.missed().await;
  eventually("the room was never shown refused", async || {
    standing(&app, "lobby").await == Some(true)
  })
  .await;
  assert_eq!(app.state.state.current().rooms, Vec::<String>::new());
}

#[tokio::test]
async fn a_room_whose_leave_the_server_never_answers_is_listed_no_more() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::start(|request| match request {
    ServerRequest::JoinRoom(join) => vec![let_in(join)],
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  join(&app, &mut server, "lobby").await;
  app.call("DELETE", "/api/v0/rooms/joined/lobby", None).await;
  assert_eq!(listed(&app).await, Vec::<String>::new());
  assert_eq!(app.state.state.current().rooms, Vec::<String>::new());
}

#[tokio::test]
async fn a_join_whose_request_is_dropped_holds_nothing_for_the_room_once_it_ends() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::start(|_| Vec::new()).await;
  server.login(&app).await;
  let request = Some(json!({ "name": "lobby" }));
  tokio::select! {
    (status, _) = app.call("POST", "/api/v0/rooms/joined", request) => {
      panic!("answered {status} before the server did");
    }
    () = server.received(joins("lobby")) => {}
  }
  // the request is gone; the server refuses the join it sent
  server.send(vec![ServerResponse::CannotJoinRoom(CannotJoinRoom {
    room: "lobby".into(),
  })]);
  let messaging = &app.state.messaging;
  eventually("the join left the room heard", async || {
    !testing::hears(messaging, "lobby")
  })
  .await;
  assert_eq!(standing(&app, "lobby").await, None);
}

#[tokio::test]
async fn the_room_list_is_asked_for_once_a_minute_at_most() {
  let app = soulseek::app(TRUSTED).await;
  let asked = Arc::new(AtomicUsize::new(0));
  let counted = asked.clone();
  let server = Server::start(move |request| match request {
    ServerRequest::RoomList => {
      counted.fetch_add(1, Ordering::SeqCst);
      vec![ServerResponse::RoomList(RoomList::default())]
    }
    _ => Vec::new(),
  })
  .await;
  server.login(&app).await;
  let messaging = &app.state.services.messaging;
  messaging.available_rooms().await.unwrap();
  messaging.available_rooms().await.unwrap();
  assert_eq!(
    asked.load(Ordering::SeqCst),
    1,
    "the list of a moment ago is served"
  );
  // the clock moves on by the minute and then runs again, as the socket needs it to
  tokio::time::pause();
  tokio::time::advance(testing::LIST_FOR).await;
  tokio::time::resume();
  messaging.available_rooms().await.unwrap();
  assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_room_list_asked_for_is_not_kept_again_after_a_change_forgot_it() {
  let app = soulseek::app(TRUSTED).await;
  let mut server = Server::silent().await;
  server.login(&app).await;
  let messaging = &app.state.services.messaging;
  let ask = messaging.available_rooms();
  let forget = testing::forget_room_list(&app.state.messaging);
  tokio::pin!(ask, forget);
  tokio::select! {
    _ = &mut ask => panic!("the list was served before the server was asked"),
    () = server.received(|r| matches!(r, ServerRequest::RoomList).then_some(())) => {}
  }
  // the forget waits for the list behind the ask, so it runs before the answer's event
  tokio::select! {
    biased;
    () = &mut forget => panic!("the list was forgotten while the ask held it"),
    () = std::future::ready(()) => {}
  }
  server.send(vec![ServerResponse::RoomList(RoomList::default())]);
  let (asked, ()) = tokio::join!(ask, forget);
  asked.unwrap();
  server.sent_handled(&app).await;
  // the list forgotten is asked for again
  let answer = async {
    server
      .received(|r| matches!(r, ServerRequest::RoomList).then_some(()))
      .await;
    server.send(vec![ServerResponse::RoomList(RoomList::default())]);
  };
  let (asked, ()) = tokio::join!(messaging.available_rooms(), answer);
  asked.unwrap();
}
