//! The chats: private conversations of 50 to 2,000 messages with some of the peers, and the
//! history of a few rooms joined by asking.

use chrono::{DateTime, Duration, Utc};
use rand::RngExt;
use rand::rngs::StdRng;
use reseek_messaging::testing::{PrivateLine, RoomLine, write_conversation, write_room};
use reseek_shares::db::{Database, DbError};

use crate::names::{Peer, between, bursts, pick, saying};

/// How many private conversations are written.
const CONVERSATIONS: usize = 30;

/// How many messages the longest conversations hold, the rest holding 50 to 400.
const LONGEST: [usize; 3] = [2_000, 1_200, 800];

/// The rooms, with how many messages each heard.
const ROOMS: &[(&str, usize)] = &[
  ("indie", 3_000),
  ("electronic", 1_500),
  ("jazz", 600),
  ("日本の音楽", 250),
];

/// How many users talk in a room.
const TALKERS: usize = 120;

/// What was written.
pub struct Seeded {
  pub conversations: usize,
  pub private_messages: usize,
  pub rooms: usize,
  pub room_messages: usize,
}

/// Writes [`CONVERSATIONS`] conversations with the first of `peers` and the history of
/// [`ROOMS`], in which the peers talk, all within the last month.
pub async fn seed(
  db: &Database,
  rng: &mut StdRng,
  peers: &[Peer],
  now: DateTime<Utc>,
) -> Result<Seeded, DbError> {
  let month = now - Duration::days(30);
  let conversations: Vec<(String, Vec<PrivateLine>, usize)> = peers
    .iter()
    .take(CONVERSATIONS)
    .enumerate()
    .map(|(index, peer)| {
      let count = LONGEST
        .get(index)
        .copied()
        .unwrap_or_else(|| rng.random_range(50..400));
      let start = between(rng, month, now - Duration::days(2));
      let lines = bursts(rng, start, now - Duration::minutes(10), count)
        .into_iter()
        .map(|at| PrivateLine {
          at,
          text: saying(rng),
          inbound: rng.random_bool(0.55),
        })
        .collect();
      // one conversation in five has something not read yet
      let unread = if index % 5 == 4 {
        rng.random_range(1..6)
      } else {
        0
      };
      (peer.username.clone(), lines, unread)
    })
    .collect();
  let rooms: Vec<(&str, DateTime<Utc>, Vec<RoomLine>, usize)> = ROOMS
    .iter()
    .map(|(room, count)| {
      let joined_at = between(rng, month, month + Duration::days(3));
      let lines = bursts(rng, joined_at, now - Duration::minutes(10), *count)
        .into_iter()
        .map(|at| RoomLine {
          at,
          username: pick(rng, &peers[..TALKERS.min(peers.len())])
            .username
            .clone(),
          text: saying(rng),
          is_self: false,
          is_mention: rng.random_bool(0.01),
        })
        .collect();
      (*room, joined_at, lines, rng.random_range(0..40))
    })
    .collect();
  let seeded = Seeded {
    conversations: conversations.len(),
    private_messages: conversations.iter().map(|(_, lines, _)| lines.len()).sum(),
    rooms: rooms.len(),
    room_messages: rooms.iter().map(|(_, _, lines, _)| lines.len()).sum(),
  };
  db.write(move |conn| {
    for (username, lines, unread) in &conversations {
      write_conversation(conn, username, lines, *unread)?;
    }
    for (room, joined_at, lines, unread) in &rooms {
      write_room(conn, room, *joined_at, lines, *unread)?;
    }
    Ok(())
  })
  .await?;
  Ok(seeded)
}
