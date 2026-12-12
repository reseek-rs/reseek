//! What the daemon's tests reach inside the engine: `messaging.db`, a room's history and turn,
//! the rooms we are in, and how long the room list is kept.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use api_types::messaging::rooms::HistoryGap;
use chrono::{DateTime, Utc};
use reseek_core::turns::Turn;
use reseek_shares::db::Database;
use soulseek_client::soulseek_proto::server::RoomData;

use crate::Messaging;
use crate::rooms::history::{self, Arrived};

/// How long the server's room list is served again before it is asked for anew, for a test that
/// moves the clock past it.
pub const LIST_FOR: std::time::Duration = crate::rooms::LIST_FOR;

/// `messaging.db`, for a test that holds its writer while a message is sent, or writes the
/// sessions an earlier run left.
pub fn database(messaging: &Messaging) -> &Database {
  &messaging.db
}

/// Notes `room` joined by asking, as a private room when `private`, as an earlier run left it,
/// so the next login joins it.
pub async fn joined_before(messaging: &Messaging, room: &str, private: bool) {
  let room = room.to_string();
  messaging
    .db
    .write(move |conn| history::joined(conn, &room, Utc::now(), true, private))
    .await
    .unwrap();
}

/// Stores `message` by `username` in `room`'s history as heard at `at`, for a test of a history
/// older than the session it runs in.
pub async fn heard(
  messaging: &Messaging,
  room: &str,
  username: &str,
  message: &str,
  at: DateTime<Utc>,
) {
  let arrived = Arrived {
    room: room.to_string(),
    timestamp: at,
    username: username.to_string(),
    message: message.to_string(),
    is_self: false,
    is_mention: false,
    hidden: false,
  };
  messaging
    .db
    .write(move |conn| history::insert(conn, &arrived).map(drop))
    .await
    .unwrap();
}

/// Puts us in the room of `data` as `us`, as the server's answer to our join would, with no
/// server to ask.
pub fn enter(messaging: &Messaging, data: &RoomData, us: &str) {
  messaging.rooms.tracker().joined(data, us);
}

/// Pushes the gap the running session left to each room we are in, as a login does.
pub async fn push_gap(messaging: &Messaging) {
  messaging.push_gap().await;
}

/// The gaps in every room's history the session log holds, oldest first: the API only shows
/// those of one room within its messages.
pub async fn history_gaps(messaging: &Messaging) -> Vec<HistoryGap> {
  messaging.history_gaps().await
}

/// Takes `room`'s turn, so a join or a read of the room waits until it is dropped.
pub async fn room_turn(messaging: &Messaging, room: &str) -> Turn {
  messaging.rooms.joins.take(room).await
}

/// Whether the events of `room` are heard, from the moment its join is asked until we are out
/// of it. Nothing shows a room being joined.
pub fn hears(messaging: &Messaging, room: &str) -> bool {
  messaging.rooms.tracker().hears(room)
}

/// Forgets the room list kept, as a change to our private rooms does, at a moment the test
/// picks.
pub async fn forget_room_list(messaging: &Messaging) {
  messaging.forget_room_list().await;
}
