//! The search history: finished searches with the responses they took, most of them a few
//! dozen, three as full as the default limits let a search get.

use api_types::search::{
  File, FileAttribute, FileAttributeType, Search, SearchOutcome, SearchRequest, SearchResponse,
  SearchScope, SearchState, SearchTimeout,
};
use chrono::{DateTime, Duration, Utc};
use rand::RngExt;
use rand::rngs::StdRng;
use reseek_searches::testing::write_finished;
use reseek_shares::db::{Database, DbError};

use crate::names::{self, Album, Peer, Track, between, pick};

/// How many searches are written.
const SEARCHES: usize = 40;

/// How many of them are full.
const FULL: usize = 3;

/// What was written.
pub struct Seeded {
  pub searches: usize,
  pub responses: usize,
  pub files: usize,
}

fn file(peer: &Peer, album: &Album, track: &Track, locked: bool) -> File {
  let attribute = |attribute_type, value| FileAttribute {
    attribute_type,
    value,
  };
  let mut attributes = Vec::new();
  if let Some(seconds) = track.seconds {
    attributes.push(attribute(
      FileAttributeType::BitRate,
      album.format.bit_rate(),
    ));
    attributes.push(attribute(FileAttributeType::Length, seconds));
    match album.format.resolution() {
      Some((rate, depth)) => {
        attributes.push(attribute(FileAttributeType::SampleRate, rate));
        attributes.push(attribute(FileAttributeType::BitDepth, depth));
      }
      None => attributes.push(attribute(
        FileAttributeType::VariableBitRate,
        u32::from(album.format.is_variable()),
      )),
    }
  }
  let audio = track.seconds.is_some();
  File {
    code: 1,
    filename: album.path(&peer.root, track),
    size: track.size,
    // most clients leave it empty and let the name say it
    extension: String::new(),
    bit_rate: audio.then(|| album.format.bit_rate()),
    length: track.seconds,
    is_variable_bit_rate: (audio && album.format.resolution().is_none())
      .then(|| album.format.is_variable()),
    sample_rate: album.format.resolution().filter(|_| audio).map(|r| r.0),
    bit_depth: album.format.resolution().filter(|_| audio).map(|r| r.1),
    is_locked: locked,
    suspect: None,
    attribute_count: u32::try_from(attributes.len()).unwrap_or(u32::MAX),
    attributes,
  }
}

/// A response of `peer` with `count` files, whole albums of them, one in ten responses with
/// some of its files locked.
fn response(rng: &mut StdRng, peer: &Peer, token: u32, count: usize) -> SearchResponse {
  let mut files = Vec::with_capacity(count);
  while files.len() < count {
    let album = names::album(rng);
    let left = count - files.len();
    files.extend(
      album
        .tracks
        .iter()
        .take(left)
        .map(|track| file(peer, &album, track, false)),
    );
  }
  let locked = if rng.random_bool(0.1) {
    let from = files.len() - rng.random_range(1..=files.len().min(12));
    let mut locked = files.split_off(from);
    for file in &mut locked {
      file.is_locked = true;
    }
    locked
  } else {
    Vec::new()
  };
  let count = |files: &[File]| u32::try_from(files.len()).unwrap_or(u32::MAX);
  SearchResponse {
    username: peer.username.clone(),
    country: peer.country.clone(),
    token,
    has_free_upload_slot: rng.random_bool(0.6),
    upload_speed: peer.speed,
    queue_length: Some(if rng.random_bool(0.5) {
      0
    } else {
      rng.random_range(1..400)
    }),
    file_count: count(&files),
    locked_file_count: count(&locked),
    files,
    locked_files: locked,
  }
}

/// Writes [`SEARCHES`] searches of the last month answered by `peers`, [`FULL`] of them with
/// as many responses and files as a search takes by default before it ends.
pub async fn seed(
  db: &Database,
  rng: &mut StdRng,
  peers: &[Peer],
  now: DateTime<Utc>,
) -> Result<Seeded, DbError> {
  // a search asked for with its text alone, which holds the default limits
  let defaults: SearchRequest = serde_json::from_value(serde_json::json!({ "searchText": "x" }))
    .expect("a search request needs only its text");
  let SearchTimeout::Milliseconds(timeout) = defaults.search_timeout else {
    panic!("the default search timeout is a number of milliseconds");
  };
  let timeout = Duration::milliseconds(i64::try_from(timeout).unwrap_or(i64::MAX));
  let mut searches = Vec::with_capacity(SEARCHES);
  for number in 0..SEARCHES {
    let token: u32 = rng.random();
    let full = number < FULL;
    let responders = if full {
      defaults.response_limit as usize
    } else {
      rng.random_range(8..70)
    };
    let responses: Vec<SearchResponse> = (0..responders)
      .map(|_| {
        let files = if full {
          (defaults.file_limit / defaults.response_limit) as usize
        } else {
          rng.random_range(1..45)
        };
        let peer = pick(rng, peers);
        response(rng, peer, token, files)
      })
      .collect();
    let album = names::album(rng);
    let started_at = between(rng, now - Duration::days(30), now - Duration::minutes(5));
    let total = |count: fn(&SearchResponse) -> u32| responses.iter().map(count).sum::<u32>();
    let search = Search {
      id: names::id(rng),
      search_text: names::search_text(rng, &album),
      token,
      scope: SearchScope::default(),
      state: SearchState::Completed(if full {
        SearchOutcome::ResponseLimitReached
      } else {
        SearchOutcome::TimedOut
      }),
      started_at,
      // a full search ends as soon as it is full
      ended_at: Some(started_at + if full { timeout / 3 } else { timeout }),
      response_count: u32::try_from(responses.len()).unwrap_or(u32::MAX),
      file_count: total(|response| response.file_count),
      locked_file_count: total(|response| response.locked_file_count),
      // the store counts the bytes it keeps
      response_bytes: 0,
      responses: None,
    };
    searches.push((search, responses));
  }
  let seeded = Seeded {
    searches: searches.len(),
    responses: searches.iter().map(|(_, r)| r.len()).sum(),
    files: searches
      .iter()
      .flat_map(|(_, responses)| responses)
      .map(|response| response.files.len() + response.locked_files.len())
      .sum(),
  };
  db.write(move |conn| {
    for (search, responses) in &searches {
      let written = write_finished(conn, search, responses)?;
      assert!(written, "the seeded search {} was not written", search.id);
    }
    Ok(())
  })
  .await?;
  Ok(seeded)
}
