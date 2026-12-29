//! The reports against what they say they count, worked out here row by row over a history
//! written the way the engines write it: hundreds of transfers of five users both ways, with
//! every outcome, unfinished and removed ones among them, and times to the microsecond across
//! ten days, two of them ending right on the window's ends.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use api_types::reports::{
  DirectoriesQuery, FailureCountsQuery, FailuresQuery, HistogramQuery, LeaderboardQuery,
  LeaderboardSort, SummaryQuery, TransferSummary,
};
use api_types::transfers::TransferDirection::{self, Download, Upload};
use api_types::transfers::{SortOrder, TransferOutcome};
use chrono::{DateTime, Duration, Utc};
use reseek_transfer_records::fixtures::transfers;
use reseek_transfer_records::state::State;
use reseek_transfer_records::{Record, direction_text, store};

use super::{Reports, Width, Window};

const USERS: [&str; 5] = ["alice", "bob", "carol", "dave", "erin"];
const STATES: [State; 11] = [
  State::Completed(TransferOutcome::Succeeded),
  State::Completed(TransferOutcome::Succeeded),
  State::Completed(TransferOutcome::Succeeded),
  State::Completed(TransferOutcome::Succeeded),
  State::Completed(TransferOutcome::Canceled),
  State::Completed(TransferOutcome::TimedOut),
  State::Completed(TransferOutcome::Errored),
  State::Completed(TransferOutcome::Rejected),
  State::Completed(TransferOutcome::Aborted),
  State::WAITING,
  State::InProgress,
];
const EXCEPTIONS: [Option<&str>; 4] = [
  Some("File not shared."),
  Some("Remote file not found: C:\\x"),
  Some("Transfer timed out"),
  None,
];

/// A small generator of numbers that repeat from run to run.
struct Dice(u64);

impl Dice {
  fn below(&mut self, n: u64) -> u64 {
    self.0 ^= self.0 << 13;
    self.0 ^= self.0 >> 7;
    self.0 ^= self.0 << 17;
    self.0 % n
  }

  fn pick<T: Copy>(&mut self, items: &[T]) -> T {
    items[self.below(items.len() as u64) as usize]
  }

  /// `at` moved on by up to `seconds` and a fraction of a second.
  fn after(&mut self, at: DateTime<Utc>, seconds: u64) -> DateTime<Utc> {
    at + Duration::seconds(self.below(seconds) as i64)
      + Duration::microseconds(self.below(1_000_000) as i64)
  }
}

fn base() -> DateTime<Utc> {
  "2026-03-01T00:00:00Z".parse().unwrap()
}

/// The window most reports are asked about, its ends in the middle of seconds.
fn window() -> Window {
  Window {
    since: base() + Duration::days(2) + Duration::microseconds(123_456),
    before: base() + Duration::days(8) + Duration::microseconds(654_321),
  }
}

fn history() -> Vec<Record> {
  let mut dice = Dice(0x5eed_cafe_f00d);
  let mut records = Vec::new();
  for n in 0..400 {
    let username = dice.pick(&USERS);
    let filename = match dice.below(3) {
      0 => format!(
        "@@music\\{}\\Album {}\\{n}.flac",
        dice.pick(&USERS),
        dice.below(3)
      ),
      1 => format!("music/{}/{n}.mp3", dice.pick(&USERS)),
      _ => format!("{n}.ogg"),
    };
    let size = 1 + dice.below(50_000_000);
    let mut record = if dice.below(2) == 0 {
      Record::download(username, &filename, size)
    } else {
      Record::upload(username, &filename, size)
    };
    record.state = dice.pick(&STATES);
    record.requested_at = dice.after(base(), 10 * 86_400);
    record.enqueued_at = (dice.below(5) > 0).then(|| dice.after(record.requested_at, 600));
    record.started_at = match record.enqueued_at {
      Some(enqueued) if dice.below(4) > 0 => Some(dice.after(enqueued, 300)),
      _ => None,
    };
    if record.is_completed() {
      let from = record.started_at.unwrap_or(record.requested_at);
      record.ended_at = Some(dice.after(from, 3600));
    }
    record.average_speed = dice.below(10_000_000) as f64 / 7.0;
    record.bytes_transferred = dice.below(size);
    if failed(&record) {
      record.exception = dice.pick(&EXCEPTIONS).map(str::to_string);
    }
    record.removed = dice.below(5) == 0;
    records.push(record);
  }
  for ended in [window().since, window().before] {
    let mut record = Record::upload("alice", "music/edge/x.mp3", 10);
    record.state = State::Completed(TransferOutcome::Succeeded);
    record.requested_at = ended - Duration::minutes(5);
    record.ended_at = Some(ended);
    records.push(record);
  }
  records
}

async fn written(records: &[Record]) -> Reports {
  let db = transfers().await;
  let records = records.to_vec();
  db.write(move |conn| {
    for record in &records {
      store::insert(conn, record)?;
    }
    Ok(())
  })
  .await
  .unwrap();
  Reports::new(db)
}

/// How `record` ended, none while it is unfinished.
fn outcome_of(record: &Record) -> Option<TransferOutcome> {
  match record.state {
    State::Completed(outcome) => Some(outcome),
    _ => None,
  }
}

fn succeeded(record: &Record) -> bool {
  outcome_of(record) == Some(TransferOutcome::Succeeded)
}

fn failed(record: &Record) -> bool {
  outcome_of(record).is_some_and(|outcome| outcome != TransferOutcome::Succeeded)
}

fn ended_in(record: &Record, window: Window) -> bool {
  record
    .ended_at
    .is_some_and(|ended| window.since <= ended && ended < window.before)
}

/// Whole seconds since the epoch, the fraction cut off.
fn unix(at: DateTime<Utc>) -> i64 {
  at.timestamp()
}

fn mean(values: &[f64]) -> f64 {
  if values.is_empty() {
    0.0
  } else {
    values.iter().sum::<f64>() / values.len() as f64
  }
}

/// The waits from queued to started, and the times from started to ended, of `rows`.
fn waits_and_durations(rows: &[&Record]) -> (Vec<f64>, Vec<f64>) {
  let waits = rows
    .iter()
    .filter_map(|r| Some((unix(r.started_at?) - unix(r.enqueued_at?)) as f64))
    .collect();
  let durations = rows
    .iter()
    .filter_map(|r| Some((unix(r.ended_at?) - unix(r.started_at?)) as f64))
    .collect();
  (waits, durations)
}

fn summarized(rows: &[&Record]) -> TransferSummary {
  let (waits, durations) = waits_and_durations(rows);
  let speeds: Vec<f64> = rows.iter().map(|r| r.average_speed).collect();
  TransferSummary {
    total_bytes: rows.iter().map(|r| r.size).sum(),
    count: rows.len() as u64,
    distinct_users: rows
      .iter()
      .map(|r| &r.username)
      .collect::<BTreeSet<_>>()
      .len() as u64,
    average_speed: mean(&speeds),
    average_wait_seconds: mean(&waits),
    average_duration_seconds: mean(&durations),
  }
}

/// The finished `rows` by outcome.
fn by_outcome(rows: &[&Record]) -> BTreeMap<TransferOutcome, TransferSummary> {
  let mut grouped: BTreeMap<TransferOutcome, Vec<&Record>> = BTreeMap::new();
  for row in rows {
    let ended = outcome_of(row).expect("a finished row has an outcome");
    grouped.entry(ended).or_default().push(row);
  }
  grouped
    .into_iter()
    .map(|(outcome, rows)| (outcome, summarized(&rows)))
    .collect()
}

fn same(found: &TransferSummary, expected: &TransferSummary, what: &str) {
  let close = |a: f64, b: f64| (a - b).abs() <= 1e-6 * b.abs().max(1.0);
  assert_eq!(
    (found.total_bytes, found.count, found.distinct_users),
    (
      expected.total_bytes,
      expected.count,
      expected.distinct_users
    ),
    "{what}"
  );
  assert!(
    close(found.average_speed, expected.average_speed),
    "{what}: {found:?} {expected:?}"
  );
  assert!(
    close(found.average_wait_seconds, expected.average_wait_seconds),
    "{what}: {found:?} {expected:?}"
  );
  assert!(
    close(
      found.average_duration_seconds,
      expected.average_duration_seconds
    ),
    "{what}: {found:?} {expected:?}"
  );
}

fn same_outcomes(
  found: &BTreeMap<TransferOutcome, TransferSummary>,
  expected: &BTreeMap<TransferOutcome, TransferSummary>,
  what: &str,
) {
  assert_eq!(
    found.keys().collect::<Vec<_>>(),
    expected.keys().collect::<Vec<_>>(),
    "{what}"
  );
  for (outcome, summary) in expected {
    same(&found[outcome], summary, &format!("{what} {outcome:?}"));
  }
}

fn going(records: &[Record], direction: TransferDirection) -> impl Iterator<Item = &Record> {
  records.iter().filter(move |r| r.direction == direction)
}

/// A filename without its last segment and the separators before it.
fn directory(filename: &str) -> String {
  match filename.rfind(['/', '\\']) {
    Some(cut) => filename[..cut].trim_end_matches(['/', '\\']).to_string(),
    None => String::new(),
  }
}

#[tokio::test]
async fn the_totals_count_every_finished_transfer_in_the_window_by_outcome() {
  let records = history();
  let reports = written(&records).await;
  let window = window();
  for (direction, username) in [(None, None), (Some(Upload), None), (None, Some("bob"))] {
    let query = SummaryQuery {
      direction,
      username: username.map(str::to_string),
      ..SummaryQuery::default()
    };
    let found = reports.summary(window, query).await.unwrap();
    let picked: Vec<&Record> = records
      .iter()
      .filter(|r| ended_in(r, window) && r.is_completed())
      .filter(|r| direction.is_none_or(|d| r.direction == d))
      .filter(|r| username.is_none_or(|u| r.username == u))
      .collect();
    for (side, found) in [
      (Download, &found.directions.download),
      (Upload, &found.directions.upload),
    ] {
      let rows: Vec<&Record> = picked
        .iter()
        .copied()
        .filter(|r| r.direction == side)
        .collect();
      same_outcomes(
        found,
        &by_outcome(&rows),
        &format!("{direction:?} {username:?} {side:?}"),
      );
    }
    let succeeded: BTreeSet<&str> = picked
      .iter()
      .filter(|r| succeeded(r))
      .map(|r| r.username.as_str())
      .collect();
    assert_eq!(found.distinct_users, succeeded.len() as u64);
  }
}

#[tokio::test]
async fn the_histogram_buckets_by_epoch_aligned_ends_without_its_window_s_end() {
  let records = history();
  let reports = written(&records).await;
  let window = window();
  for width in [
    Width::Buckets(NonZeroU32::new(84).unwrap()),
    Width::Minutes(NonZeroU32::new(720).unwrap()),
  ] {
    let found = reports
      .histogram(window, width, HistogramQuery::default())
      .await
      .unwrap();
    let keys: Vec<i64> = found
      .keys()
      .map(|key| key.parse::<DateTime<Utc>>().unwrap().timestamp())
      .collect();
    let step = keys[1] - keys[0];
    assert!(
      keys.windows(2).all(|pair| pair[1] - pair[0] == step),
      "{width:?}"
    );
    assert_eq!(keys[0] % step, 0, "aligned to the epoch");
    assert!(keys[0] <= unix(window.since) && unix(window.since) < keys[0] + step);
    let last = *keys.last().unwrap();
    assert!(last < window.before.timestamp() + 1 && window.before.timestamp() < last + step);
    let mut expected: BTreeMap<(i64, &str), Vec<&Record>> = BTreeMap::new();
    let mut counted = 0;
    for record in &records {
      let Some(ended) = record.ended_at else {
        continue;
      };
      if !record.is_completed() || !ended_in(record, window) {
        continue;
      }
      let key = unix(ended).div_euclid(step) * step;
      expected
        .entry((key, direction_text(record.direction)))
        .or_default()
        .push(record);
      counted += 1;
    }
    assert!(
      counted > 100 && expected.len() > 20,
      "{counted} in {} buckets",
      expected.len()
    );
    for (key, summaries) in &found {
      let at = key.parse::<DateTime<Utc>>().unwrap().timestamp();
      for (side, found) in [(Download, &summaries.download), (Upload, &summaries.upload)] {
        let rows = expected
          .remove(&(at, direction_text(side)))
          .unwrap_or_default();
        let mut wanted = by_outcome(&rows);
        for (outcome, summary) in wanted.iter_mut() {
          // a bucket's speed is its bytes over the seconds its transfers took
          let these: Vec<&Record> = rows
            .iter()
            .copied()
            .filter(|r| outcome_of(r) == Some(*outcome))
            .collect();
          let seconds: f64 = waits_and_durations(&these).1.iter().sum();
          summary.average_speed = if seconds == 0.0 {
            0.0
          } else {
            summary.total_bytes as f64 / seconds
          };
        }
        same_outcomes(found, &wanted, &format!("{width:?} {key} {side:?}"));
      }
    }
    assert!(
      expected.is_empty(),
      "every transfer of the window is in a bucket"
    );
  }
}

#[tokio::test]
async fn the_rankings_order_users_and_directories_as_they_say() {
  let records = history();
  let reports = written(&records).await;
  let window = window();
  for direction in [Download, Upload] {
    let mut by_user: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
    for record in going(&records, direction).filter(|r| succeeded(r) && ended_in(r, window)) {
      by_user.entry(&record.username).or_default().push(record);
    }
    for sort in [
      LeaderboardSort::Count,
      LeaderboardSort::TotalBytes,
      LeaderboardSort::AverageSpeed,
    ] {
      for order in [SortOrder::Asc, SortOrder::Desc] {
        let query = LeaderboardQuery {
          direction,
          since: None,
          before: None,
          sort,
          order,
          offset: 1,
          limit: 3,
        };
        let page = reports.leaderboard(window, query).await.unwrap();
        assert_eq!(page.total, by_user.len() as u64, "every user ranked");
        let found = page.items;
        let mut expected: Vec<(&str, TransferSummary)> = by_user
          .iter()
          .map(|(user, rows)| {
            (
              *user,
              TransferSummary {
                distinct_users: 1,
                ..summarized(rows)
              },
            )
          })
          .collect();
        let key = |s: &TransferSummary| match sort {
          LeaderboardSort::Count => s.count as f64,
          LeaderboardSort::TotalBytes => s.total_bytes as f64,
          LeaderboardSort::AverageSpeed => s.average_speed,
        };
        expected.sort_by(|a, b| {
          let ordered = key(&a.1).total_cmp(&key(&b.1));
          let ordered = if order == SortOrder::Desc {
            ordered.reverse()
          } else {
            ordered
          };
          ordered.then(b.0.cmp(a.0))
        });
        let expected: Vec<_> = expected.into_iter().skip(1).take(3).collect();
        let names: Vec<&str> = found.iter().map(|e| e.username.as_str()).collect();
        let wanted: Vec<&str> = expected.iter().map(|(user, _)| *user).collect();
        assert_eq!(names, wanted, "{direction:?} {sort:?} {order:?}");
        assert_eq!(names.len(), 3, "a full page");
        for (entry, (_, summary)) in found.iter().zip(&expected) {
          same(&entry.summary, summary, &entry.username);
        }
      }
    }
  }
  let page = reports
    .directories(
      window,
      DirectoriesQuery {
        since: None,
        before: None,
        username: None,
        offset: 0,
        limit: 100,
      },
    )
    .await
    .unwrap();
  let mut by_directory: BTreeMap<String, Vec<&Record>> = BTreeMap::new();
  for record in going(&records, Upload).filter(|r| succeeded(r) && ended_in(r, window)) {
    by_directory
      .entry(directory(&record.filename))
      .or_default()
      .push(record);
  }
  let mut expected: Vec<(String, u64, u64)> = by_directory
    .into_iter()
    .map(|(directory, rows)| {
      let users = rows
        .iter()
        .map(|r| &r.username)
        .collect::<BTreeSet<_>>()
        .len() as u64;
      (directory, rows.len() as u64, users)
    })
    .collect();
  expected.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)).then(a.0.cmp(&b.0)));
  assert_eq!(page.total, expected.len() as u64);
  let found: Vec<(String, u64, u64)> = page
    .items
    .into_iter()
    .map(|d| (d.directory, d.count, d.distinct_users))
    .collect();
  assert_eq!(found, expected);
}

#[tokio::test]
async fn the_failures_list_and_count_only_failed_transfers() {
  let records = history();
  let reports = written(&records).await;
  let window = window();
  for direction in [Download, Upload] {
    let failed: Vec<&Record> = going(&records, direction)
      .filter(|r| failed(r) && ended_in(r, window))
      .collect();
    for order in [SortOrder::Asc, SortOrder::Desc] {
      let query = FailuresQuery {
        direction,
        since: None,
        before: None,
        username: None,
        error: None,
        order,
        offset: 2,
        limit: 7,
      };
      let page = reports.failures(window, query).await.unwrap();
      assert_eq!(page.total, failed.len() as u64, "every failure counted");
      let found = page.items;
      let mut expected = failed.clone();
      expected.sort_by_key(|r| (r.ended_at, r.id.to_string()));
      if order == SortOrder::Desc {
        expected.reverse();
      }
      let wanted: Vec<_> = expected.iter().skip(2).take(7).map(|r| r.id).collect();
      let ids: Vec<_> = found.iter().map(|d| d.id).collect();
      assert_eq!(ids, wanted, "{direction:?} {order:?}");
      assert_eq!(ids.len(), 7, "a full page");
    }
    let mut counts: BTreeMap<Option<&str>, Vec<&Record>> = BTreeMap::new();
    for record in &failed {
      counts
        .entry(record.exception.as_deref())
        .or_default()
        .push(record);
    }
    let mut expected: Vec<(Option<String>, u64, u64)> = counts
      .into_iter()
      .map(|(exception, rows)| {
        let users = rows
          .iter()
          .map(|r| &r.username)
          .collect::<BTreeSet<_>>()
          .len() as u64;
        (exception.map(str::to_string), rows.len() as u64, users)
      })
      .collect();
    expected.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let query = FailureCountsQuery {
      direction,
      since: None,
      before: None,
      username: None,
      offset: 0,
      limit: 25,
    };
    let page = reports.failure_counts(window, query).await.unwrap();
    assert_eq!(page.total, expected.len() as u64, "every message counted");
    let found: Vec<(Option<String>, u64, u64)> = page
      .items
      .into_iter()
      .map(|c| (c.error, c.count, c.distinct_users))
      .collect();
    assert_eq!(found, expected, "{direction:?}");
    assert_eq!(found.len(), EXCEPTIONS.len(), "every message, and none");
  }
  let user = reports.user("dave", window).await.unwrap();
  let theirs: Vec<&Record> = going(&records, Download)
    .filter(|r| r.username == "dave" && r.is_completed() && ended_in(r, window))
    .collect();
  same_outcomes(&user.download.summary, &by_outcome(&theirs), "dave");
  let count = |outcomes: &[TransferOutcome]| {
    theirs
      .iter()
      .filter(|r| outcome_of(r).is_some_and(|o| outcomes.contains(&o)))
      .count() as u64
  };
  use TransferOutcome::*;
  assert_eq!(user.download.statistics.total, theirs.len() as u64);
  assert_eq!(user.download.statistics.succeeded, count(&[Succeeded]));
  assert_eq!(
    user.download.statistics.failed,
    count(&[TimedOut, Errored, Rejected, Aborted])
  );
  assert_eq!(user.download.statistics.canceled, count(&[Canceled]));
  let mut by_message: BTreeMap<Option<String>, u64> = BTreeMap::new();
  for record in theirs.iter().filter(|r| failed(r)) {
    *by_message.entry(record.exception.clone()).or_default() += 1;
  }
  let mut expected: Vec<(Option<String>, u64)> = by_message.into_iter().collect();
  expected.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
  let found: Vec<(Option<String>, u64)> = user
    .download
    .failures
    .into_iter()
    .map(|c| (c.error, c.count))
    .collect();
  assert_eq!(found, expected, "dave's failed downloads by message");
}
