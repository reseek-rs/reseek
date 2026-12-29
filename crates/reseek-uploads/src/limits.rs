//! What one user may queue and fetch from us: the limits of their group over the global ones,
//! leaf by leaf, and the user's figures they are held against, from one query over the user's
//! uploads. Windows are rolling: the last 24 hours and the last 7 days before now, by when an
//! upload started. A failure counts when its peer's side caused it: one canceled here, whose
//! file is gone here, or that a stop of the daemon ended does not. A megabyte is 1 000 000
//! bytes. A refused request is told why in the words other clients know.

use api_types::transfers::TransferDirection;
use api_types::transfers::{UploadLimitUsage, UploadLimitWindow, UploadLimits};
use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, params};

use reseek_config::{Limit, Limits, Options};
use reseek_shares::db::timestamp;
use reseek_transfer_records::categories::{SUCCESSFUL, UNDELIVERED};
use reseek_transfer_records::{UPLOADS_COUNTED, cleanup, direction_text};

/// What a request over the queued files limit is told; clients ask again later.
pub const TOO_MANY_FILES: &str = "Too many files";
/// What a request over the queued megabytes limit is told; clients ask again later.
pub const TOO_MANY_MEGABYTES: &str = "Too many megabytes";

/// Bytes in a megabyte of the limits.
const MEGABYTE: u64 = 1_000_000;

/// A user's upload figures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
  /// uploads queued or in progress
  pub queued_files: u64,
  /// their full sizes
  pub queued_bytes: u64,
  /// uploads started in the last 7 days that failed on their peer's side
  pub weekly_failed_files: u64,
  /// uploads started in the last 7 days that succeeded
  pub weekly_succeeded_files: u64,
  /// their sizes
  pub weekly_succeeded_bytes: u64,
  /// uploads started in the last 24 hours that failed on their peer's side
  pub daily_failed_files: u64,
  /// uploads started in the last 24 hours that succeeded
  pub daily_succeeded_files: u64,
  /// their sizes
  pub daily_succeeded_bytes: u64,
}

/// The figures of `username` at `now`, removed uploads counted too.
pub fn statistics(
  conn: &Connection,
  username: &str,
  now: DateTime<Utc>,
) -> rusqlite::Result<Statistics> {
  let week = Duration::from_std(UPLOADS_COUNTED).expect("a week is a chrono duration");
  let week = timestamp(now - week);
  let day = timestamp(now - Duration::days(1));
  // the two reasons an upload ended by a stop of the daemon is written with
  let failed = format!("{UNDELIVERED} AND (Exception IS NULL OR Exception NOT IN (?5, ?6))");
  conn.query_row(
    &format!(
      "SELECT \
         COUNT(*) FILTER (WHERE EndedAt IS NULL), \
         COALESCE(SUM(Size) FILTER (WHERE EndedAt IS NULL), 0), \
         COUNT(*) FILTER (WHERE StartedAt >= ?3 AND {failed}), \
         COUNT(*) FILTER (WHERE StartedAt >= ?3 AND {SUCCESSFUL}), \
         COALESCE(SUM(Size) FILTER (WHERE StartedAt >= ?3 AND {SUCCESSFUL}), 0), \
         COUNT(*) FILTER (WHERE StartedAt >= ?4 AND {failed}), \
         COUNT(*) FILTER (WHERE StartedAt >= ?4 AND {SUCCESSFUL}), \
         COALESCE(SUM(Size) FILTER (WHERE StartedAt >= ?4 AND {SUCCESSFUL}), 0) \
       FROM Transfers WHERE Username = ?1 AND Direction = ?2 \
         AND (EndedAt IS NULL OR StartedAt >= ?3)"
    ),
    params![
      username,
      direction_text(TransferDirection::Upload),
      week,
      day,
      cleanup::SHUT_DOWN,
      super::SHUT_DOWN
    ],
    |row| {
      let n =
        |i: usize| -> rusqlite::Result<u64> { Ok(row.get::<_, i64>(i)?.max(0).unsigned_abs()) };
      Ok(Statistics {
        queued_files: n(0)?,
        queued_bytes: n(1)?,
        weekly_failed_files: n(2)?,
        weekly_succeeded_files: n(3)?,
        weekly_succeeded_bytes: n(4)?,
        daily_failed_files: n(5)?,
        daily_succeeded_files: n(6)?,
        daily_succeeded_bytes: n(7)?,
      })
    },
  )
}

/// One window's limits after the fall-back to the global ones, `None` where nothing is limited.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Window {
  files: Option<u32>,
  megabytes: Option<u32>,
  failures: Option<u32>,
}

impl Window {
  /// `group`'s limits, each one it leaves unset taken from `global`. A `0` from either is no
  /// limit, so a group's `0` lifts the global limit instead of inheriting it.
  fn of(group: &Limit, global: &Limit) -> Self {
    let pick =
      |own: Option<u32>, inherited: Option<u32>| own.or(inherited).filter(|&limit| limit != 0);
    Self {
      files: pick(group.files, global.files),
      megabytes: pick(group.megabytes, global.megabytes),
      failures: pick(group.failures, global.failures),
    }
  }

  /// Whether the window limits anything.
  fn configured(&self) -> bool {
    self.files.is_some() || self.megabytes.is_some() || self.failures.is_some()
  }

  /// Whether one more file over `files` already counted passes the files limit.
  fn over_files(&self, files: u64) -> bool {
    self.files.is_some_and(|limit| files + 1 > u64::from(limit))
  }

  /// Whether `size` more bytes over `bytes` already counted pass the megabytes limit.
  fn over_megabytes(&self, bytes: u64, size: u64) -> bool {
    self
      .megabytes
      .is_some_and(|limit| bytes.saturating_add(size) > u64::from(limit) * MEGABYTE)
  }

  /// Whether `failed` failures reach the failures limit.
  fn over_failures(&self, failed: u64) -> bool {
    self
      .failures
      .is_some_and(|limit| failed >= u64::from(limit))
  }
}

/// The queued, daily and weekly windows of a user whose groups set `own`.
fn windows(options: &Options, own: &Limits) -> (Window, Window, Window) {
  let global = &options.transfers.upload.limits;
  (
    Window::of(&own.queued, &global.queued),
    Window::of(&own.daily, &global.daily),
    Window::of(&own.weekly, &global.weekly),
  )
}

/// Why one more upload of `size` bytes to a user whose groups set `own` with `figures` is
/// refused, `None` when it is not: the queued window first, then the last week, then the last
/// day, each checking files before megabytes. The queued window's answers are the ones clients
/// ask again after.
pub fn refusal(
  options: &Options,
  own: &Limits,
  figures: &Statistics,
  size: u64,
) -> Option<&'static str> {
  let (queued, daily, weekly) = windows(options, own);
  if queued.configured() {
    if queued.over_files(figures.queued_files) {
      return Some(TOO_MANY_FILES);
    }
    if queued.over_megabytes(figures.queued_bytes, size) {
      return Some(TOO_MANY_MEGABYTES);
    }
  }
  let periods = [
    (
      weekly,
      figures.weekly_failed_files,
      figures.weekly_succeeded_files,
      figures.weekly_succeeded_bytes,
      [
        "Too many failed transfers this week",
        "Too many files this week",
        "Too many megabytes this week",
      ],
    ),
    (
      daily,
      figures.daily_failed_files,
      figures.daily_succeeded_files,
      figures.daily_succeeded_bytes,
      [
        "Too many failed transfers today",
        "Too many files today",
        "Too many megabytes today",
      ],
    ),
  ];
  for (window, failed, files, bytes, [failures, too_many_files, too_many_megabytes]) in periods {
    if !window.configured() {
      continue;
    }
    if window.over_failures(failed) {
      return Some(failures);
    }
    if window.over_files(files) {
      return Some(too_many_files);
    }
    if window.over_megabytes(bytes, size) {
      return Some(too_many_megabytes);
    }
  }
  None
}

/// The figures of a user whose groups set `own` against their limits, per window.
pub fn usage(options: &Options, own: &Limits, figures: &Statistics) -> UploadLimits {
  let (queued, daily, weekly) = windows(options, own);
  let usage = |used: u64, limit: Option<u64>| UploadLimitUsage { used, limit };
  let bytes = |limit: Option<u32>| limit.map(|mb| u64::from(mb) * MEGABYTE);
  let period = |window: Window, failed: u64, files: u64, sent: u64| UploadLimitWindow {
    files: usage(files, window.files.map(u64::from)),
    bytes: usage(sent, bytes(window.megabytes)),
    failures: Some(usage(failed, window.failures.map(u64::from))),
  };
  UploadLimits {
    queued: UploadLimitWindow {
      files: usage(figures.queued_files, queued.files.map(u64::from)),
      bytes: usage(figures.queued_bytes, bytes(queued.megabytes)),
      failures: None,
    },
    daily: period(
      daily,
      figures.daily_failed_files,
      figures.daily_succeeded_files,
      figures.daily_succeeded_bytes,
    ),
    weekly: period(
      weekly,
      figures.weekly_failed_files,
      figures.weekly_succeeded_files,
      figures.weekly_succeeded_bytes,
    ),
  }
}

#[cfg(test)]
mod tests {
  use api_types::transfers::{TransferOutcome, TransferStates};

  use super::*;
  use reseek_config::DEFAULT_GROUP;
  use reseek_config::testing::options;
  use reseek_transfer_records::fixtures::{Row, insert, transfers};

  /// The limits the group `group` sets, or the default group's for a name it lacks.
  fn own(options: &Options, group: &str) -> Limits {
    let transfers = &options.transfers;
    let group = transfers.groups.get(group);
    let upload = group.map_or(transfers.everyones_upload(), |group| &group.upload);
    upload.limits.clone()
  }

  #[test]
  fn every_refusal_in_its_order_with_files_before_megabytes() {
    let limits = "[transfers.upload.limits]\n\
                  queued = { files = 2, megabytes = 3 }\n\
                  weekly = { files = 10, megabytes = 30, failures = 4 }\n\
                  daily = { files = 5, megabytes = 20, failures = 2 }\n";
    let options = options(limits);
    let refused = |figures: Statistics, size: u64| {
      refusal(&options, &own(&options, DEFAULT_GROUP), &figures, size)
    };
    let none = Statistics::default();
    assert_eq!(refused(none, 1_000_000), None);
    let queued_files = Statistics {
      queued_files: 2,
      queued_bytes: 3_000_000,
      ..none
    };
    assert_eq!(
      refused(queued_files, 1),
      Some("Too many files"),
      "files first"
    );
    let queued_bytes = Statistics {
      queued_bytes: 2_500_000,
      ..none
    };
    assert_eq!(refused(queued_bytes, 500_001), Some("Too many megabytes"));
    assert_eq!(refused(queued_bytes, 500_000), None, "at the limit passes");
    let cases = [
      (
        Statistics {
          weekly_failed_files: 4,
          weekly_succeeded_files: 10,
          ..none
        },
        "Too many failed transfers this week",
      ),
      (
        Statistics {
          weekly_succeeded_files: 10,
          weekly_succeeded_bytes: 30_000_000,
          ..none
        },
        "Too many files this week",
      ),
      (
        Statistics {
          weekly_succeeded_bytes: 30_000_000,
          ..none
        },
        "Too many megabytes this week",
      ),
      (
        Statistics {
          daily_failed_files: 2,
          ..none
        },
        "Too many failed transfers today",
      ),
      (
        Statistics {
          daily_succeeded_files: 5,
          ..none
        },
        "Too many files today",
      ),
      (
        Statistics {
          daily_succeeded_bytes: 20_000_000,
          ..none
        },
        "Too many megabytes today",
      ),
    ];
    for (figures, wanted) in cases {
      assert_eq!(refused(figures, 1), Some(wanted), "{figures:?}");
    }
  }

  #[test]
  fn a_group_takes_each_limit_it_leaves_unset_from_the_global_ones() {
    let options = options(
      "[transfers.upload.limits.queued]\nfiles = 1\nmegabytes = 1\n\
       [transfers.groups.friends.upload.limits.queued]\nfiles = 100\n\
       [transfers.groups.leechers.upload.limits.daily]\nfailures = 1\n",
    );
    let one_queued = Statistics {
      queued_files: 1,
      ..Statistics::default()
    };
    assert_eq!(
      refusal(&options, &own(&options, "friends"), &one_queued, 1),
      None
    );
    assert_eq!(
      refusal(&options, &own(&options, "friends"), &one_queued, 1_000_001),
      Some("Too many megabytes"),
      "the global megabytes"
    );
    assert_eq!(
      refusal(&options, &own(&options, "gone"), &one_queued, 1),
      Some("Too many files"),
      "a group the configuration lacks takes the default group's"
    );
    let failed = Statistics {
      daily_failed_files: 1,
      ..Statistics::default()
    };
    assert_eq!(
      refusal(&options, &own(&options, "leechers"), &failed, 1),
      Some("Too many failed transfers today"),
      "a window with only failures set in the group is configured"
    );
  }

  #[test]
  fn a_window_limiting_only_failures_globally_is_checked_for_a_group_without_its_own() {
    let options = options(
      "[transfers.upload.limits.daily]\nfailures = 1\n\
       [transfers.groups.friends.upload]\n",
    );
    let failed = Statistics {
      daily_failed_files: 1,
      ..Statistics::default()
    };
    assert_eq!(
      refusal(&options, &own(&options, "friends"), &failed, 1),
      Some("Too many failed transfers today")
    );
    assert_eq!(
      refusal(
        &options,
        &own(&options, "friends"),
        &Statistics::default(),
        1
      ),
      None
    );
  }

  #[test]
  fn zero_is_no_limit_in_a_group_and_globally() {
    let thousand_queued = Statistics {
      queued_files: 1000,
      ..Statistics::default()
    };
    let grouped = options(
      "[transfers.groups.friends.upload.limits.queued]\nfiles = 0\n\
       [transfers.groups.others.upload]\n",
    );
    assert_eq!(
      grouped.transfers.upload.limits.queued.files,
      Some(1000),
      "the default global limit"
    );
    assert_eq!(
      refusal(&grouped, &own(&grouped, "friends"), &thousand_queued, 1),
      None
    );
    assert_eq!(
      refusal(&grouped, &own(&grouped, "others"), &thousand_queued, 1),
      Some("Too many files"),
      "a group that leaves it unset inherits the global limit"
    );
    assert_eq!(
      refusal(&grouped, &own(&grouped, "privileged"), &thousand_queued, 1),
      None,
      "privileged users have no limits by default"
    );
    let unlimited = options("[transfers.upload.limits.queued]\nfiles = 0\n");
    assert_eq!(
      refusal(
        &unlimited,
        &own(&unlimited, DEFAULT_GROUP),
        &thousand_queued,
        1
      ),
      None
    );
    assert_eq!(
      usage(
        &unlimited,
        &own(&unlimited, DEFAULT_GROUP),
        &thousand_queued
      )
      .queued
      .files
      .limit,
      None
    );
  }

  #[tokio::test]
  async fn the_figures_count_by_when_an_upload_started_removed_ones_too() {
    let db = transfers().await;
    let now: DateTime<Utc> = "2026-05-10T12:00:00Z".parse().unwrap();
    let row = |state: TransferStates, started_hours_ago: Option<i64>, size: i64| {
      let mut row = Row::new("alice", TransferDirection::Upload, state);
      row.size = size;
      row.started_at = started_hours_ago.map(|h| now - Duration::hours(h));
      row.ended_at = state.is_completed().then_some(now);
      row
    };
    let mut removed = row(
      TransferStates::Completed(TransferOutcome::Succeeded),
      Some(30),
      7,
    );
    removed.removed = true;
    let errored = |exception: Option<&str>| {
      let mut row = row(
        TransferStates::Completed(TransferOutcome::Errored),
        Some(5),
        1,
      );
      row.exception = exception.map(str::to_string);
      row
    };
    let mut download = Row::new(
      "alice",
      TransferDirection::Download,
      TransferStates::Completed(TransferOutcome::Succeeded),
    );
    download.started_at = Some(now);
    download.ended_at = Some(now);
    insert(
      &db,
      vec![
        row(TransferStates::QueuedLocally, None, 100),
        row(TransferStates::InProgress, Some(1), 50),
        row(
          TransferStates::Completed(TransferOutcome::Succeeded),
          Some(2),
          10,
        ),
        removed,
        row(
          TransferStates::Completed(TransferOutcome::Cancelled),
          Some(3),
          1,
        ),
        row(
          TransferStates::Completed(TransferOutcome::Rejected),
          Some(100),
          1,
        ),
        errored(Some("connection reset")),
        // ended by stops of the daemon: count nowhere
        errored(Some(reseek_transfer_records::cleanup::SHUT_DOWN)),
        errored(Some(crate::SHUT_DOWN)),
        // its file gone here: counts nowhere
        row(
          TransferStates::Completed(TransferOutcome::Aborted),
          Some(4),
          1,
        ),
        row(
          TransferStates::Completed(TransferOutcome::Succeeded),
          Some(200),
          1000,
        ),
        // failed before it started: counts nowhere
        row(TransferStates::Completed(TransferOutcome::Aborted), None, 1),
        download,
      ],
    )
    .await;
    let figures = db
      .read(move |conn| statistics(conn, "alice", now))
      .await
      .unwrap();
    assert_eq!(
      figures,
      Statistics {
        queued_files: 2,
        queued_bytes: 150,
        weekly_failed_files: 2,
        weekly_succeeded_files: 2,
        weekly_succeeded_bytes: 17,
        daily_failed_files: 1,
        daily_succeeded_files: 1,
        daily_succeeded_bytes: 10,
      }
    );
  }
}
