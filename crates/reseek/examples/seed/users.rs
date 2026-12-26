//! The users list: every user of the seeded data with what the server said of them, and among
//! them our buddies with notes, the users we put in groups and the ones we blocked.
//!
//! The groups themselves are options of the configuration file, which the seeder leaves alone,
//! so the seeded memberships show as groups the configuration does not have.

use api_types::state::UserStatistics;
use api_types::users::blocking::{Block, BlockScope, BlockSource};
use api_types::users::{Buddy, UserPresence};
use chrono::{DateTime, Duration, Utc};
use rand::RngExt;
use rand::rngs::StdRng;
use reseek_shares::db::{Database, DbError};
use reseek_users::testing::{EarlierUser, write_earlier_rows};

use crate::names::{Peer, between, pick};

/// How many of the users are buddies.
const BUDDIES: usize = 30;

/// How many are in a group of ours.
const GROUPED: usize = 80;

/// How many are blocked.
const BLOCKED: usize = 12;

/// The groups users are put in.
const GROUPS: &[&str] = &["traders", "irl", "label people", "slow uploaders"];

const NOTES: &[&str] = &[
  "has the full Sun Ra discography in FLAC",
  "met at the record fair",
  "slow but reliable. be patient",
  "asked for the Can bootlegs",
  "only online on weekends",
  "shares vinyl rips, check the lineage notes first",
];

const REASONS: &[&str] = &["", "leecher", "spam in rooms", "kept re-queueing 400 files"];

/// What was written.
pub struct Seeded {
  pub users: usize,
  pub buddies: usize,
  pub grouped: usize,
  pub blocked: usize,
}

/// Writes a row for each of `peers`, first dealt with over the last year and last within the
/// last month. `strangers` is where the users we never transferred with start: the buddies, the
/// grouped and the blocked are taken from them on.
pub async fn seed(
  db: &Database,
  rng: &mut StdRng,
  peers: &[Peer],
  strangers: usize,
  now: DateTime<Utc>,
) -> Result<Seeded, DbError> {
  let rows: Vec<EarlierUser> = peers
    .iter()
    .enumerate()
    .map(|(index, peer)| {
      let first_seen_at = between(rng, now - Duration::days(365), now - Duration::days(1));
      let last_seen_at = between(rng, first_seen_at.max(now - Duration::days(30)), now);
      let special = index.checked_sub(strangers);
      let buddy = special.is_some_and(|i| i < BUDDIES);
      let grouped = special.is_some_and(|i| (BUDDIES / 2..BUDDIES / 2 + GROUPED).contains(&i));
      let blocked =
        special.is_some_and(|i| (BUDDIES + GROUPED..BUDDIES + GROUPED + BLOCKED).contains(&i));
      EarlierUser {
        username: peer.username.clone(),
        first_seen_at,
        last_seen_at,
        status: rng.random_bool(0.8).then(|| {
          let presence = *pick(
            rng,
            &[
              UserPresence::Offline,
              UserPresence::Offline,
              UserPresence::Online,
              UserPresence::Away,
            ],
          );
          (presence, rng.random_bool(0.05))
        }),
        statistics: rng.random_bool(0.85).then(|| UserStatistics {
          average_speed: peer.speed,
          directory_count: rng.random_range(0..4_000),
          // one in ten shares nothing
          file_count: if rng.random_bool(0.1) {
            0
          } else {
            rng.random_range(1..250_000)
          },
          upload_count: rng.random_range(0..60_000),
        }),
        country: peer.country.clone(),
        notes: (buddy && rng.random_bool(0.6)).then(|| pick(rng, NOTES).to_string()),
        groups: if grouped {
          vec![pick(rng, GROUPS).to_string()]
        } else {
          Vec::new()
        },
        buddy: buddy.then(|| Buddy {
          notify_presence: rng.random_bool(0.3),
        }),
        block: blocked.then(|| Block {
          username: peer.username.clone(),
          reason: pick(rng, REASONS).to_string(),
          scopes: if rng.random_bool(0.5) {
            vec![BlockScope::Uploads, BlockScope::Messages, BlockScope::Rooms]
          } else {
            vec![BlockScope::Uploads]
          },
          addresses: Vec::new(),
          created_at: Some(last_seen_at),
          // one in three ends on its own
          expires_at: rng
            .random_bool(0.33)
            .then(|| now + Duration::days(rng.random_range(1..60))),
          created_by: Some("reseek".to_string()),
          source: BlockSource::Api,
        }),
      }
    })
    .collect();
  let count = |has: fn(&EarlierUser) -> bool| rows.iter().filter(|user| has(user)).count();
  let seeded = Seeded {
    users: rows.len(),
    buddies: count(|user| user.buddy.is_some()),
    grouped: count(|user| !user.groups.is_empty()),
    blocked: count(|user| user.block.is_some()),
  };
  db.write(move |conn| write_earlier_rows(conn, &rows))
    .await?;
  Ok(seeded)
}
