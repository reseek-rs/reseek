//! What happened with one user, newest first: their transfers, our private messages with them
//! by day, and their blocks and unblocks, each kind read from where it is kept and merged here
//! a page at a time.

use std::cmp::Reverse;
use std::collections::BTreeMap;

use api_types::events::{Event, EventRecord, EventType};
use api_types::transfers::Transfer;
use api_types::users::{UserActivity, UserActivityKind, UserActivityPage, UserActivityQuery};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use reseek_core::error::ServiceError;
use reseek_core::keyset::{Before, Ties};
use reseek_shares::db::{self, read_timestamp};

use super::{Directory, transfers};

/// The place of each kind among entries of one time: blocks and unblocks, then messages, then
/// transfers.
const BLOCKS: u8 = 0;
const MESSAGES: u8 = 1;
const TRANSFERS: u8 = 2;

/// Where an entry stands among the others: newest first, those of one time by kind and then by
/// id, so an entry keeps its place from one read to the next.
type Place = (Reverse<DateTime<Utc>>, u8, String);

fn place(entry: &UserActivity) -> Place {
  let (kind, id) = match &entry.what {
    UserActivityKind::Blocked { id, .. } | UserActivityKind::Unblocked { id, .. } => {
      (BLOCKS, id.to_string())
    }
    UserActivityKind::Messages { day, .. } => (MESSAGES, day.to_string()),
    UserActivityKind::Transfer { id, .. } => (TRANSFERS, id.to_string()),
  };
  (Reverse(entry.at), kind, id)
}

/// The entry a page ended on, which the next one starts after: the `next` of a page and the
/// `before` of a query, written as the time, the kind and the id with `_` between them.
#[derive(Debug, PartialEq, Eq)]
struct Cursor {
  at: DateTime<Utc>,
  kind: u8,
  id: String,
}

impl Cursor {
  fn of(entry: &UserActivity) -> Self {
    let (Reverse(at), kind, id) = place(entry);
    Self { at, kind, id }
  }

  fn read(text: &str) -> Option<Self> {
    let mut parts = text.splitn(3, '_');
    let at = read_timestamp(parts.next()?).ok()?;
    let kind = parts.next()?.parse().ok()?;
    let id = parts.next()?.to_string();
    Some(Self { at, kind, id })
  }

  fn write(&self) -> String {
    format!("{}_{}_{}", db::timestamp(self.at), self.kind, self.id)
  }

  /// Where the read of the entries of `kind` starts so that it gives the ones after this one.
  fn before(&self, kind: u8) -> Before {
    Before {
      at: self.at,
      ties: match kind.cmp(&self.kind) {
        std::cmp::Ordering::Less => Ties::None,
        std::cmp::Ordering::Equal => Ties::After(self.id.clone()),
        std::cmp::Ordering::Greater => Ties::All,
      },
    }
  }
}

/// A transfer as an entry, at the time it ended, or was asked for while it has not.
fn transfer_entry(transfer: Transfer) -> UserActivity {
  UserActivity {
    at: transfer.ended_at.unwrap_or(transfer.requested_at),
    what: UserActivityKind::Transfer {
      id: transfer.id,
      direction: transfer.direction,
      filename: transfer.filename,
      state: transfer.state,
      exception: transfer.exception,
    },
  }
}

/// A block or an unblock as an entry.
fn block_entry(record: EventRecord) -> Option<UserActivity> {
  let what = match record.event {
    Event::UserBlocked(blocked) => UserActivityKind::Blocked {
      id: record.id,
      by: blocked.by,
      reason: blocked.reason,
    },
    Event::UserUnblocked(unblocked) => UserActivityKind::Unblocked {
      id: record.id,
      reason: unblocked.reason,
      by: unblocked.by,
    },
    // the log is asked for these two types only
    _ => return None,
  };
  Some(UserActivity {
    at: record.timestamp,
    what,
  })
}

/// The messages sent at `times` as one entry for each day of `zone` that has any, at the time
/// of the day's last one, newest first.
fn message_days(times: &[DateTime<Utc>], zone: Tz) -> Vec<UserActivity> {
  // by day and not by run, as a clock set back over midnight splits a day's messages in two runs
  let mut days: BTreeMap<NaiveDate, (DateTime<Utc>, u32)> = BTreeMap::new();
  for &at in times {
    let (last, count) = days
      .entry(at.with_timezone(&zone).date_naive())
      .or_insert((at, 0));
    *last = at.max(*last);
    *count += 1;
  }
  let mut entries: Vec<_> = days
    .into_iter()
    .map(|(day, (at, count))| UserActivity {
      at,
      what: UserActivityKind::Messages { day, count },
    })
    .collect();
  entries.sort_by_key(place);
  entries
}

/// The `limit` entries after the first `offset` of `entries` in order, and the `next` of the
/// page they make: none when no entry is left after them.
fn page(
  mut entries: Vec<UserActivity>,
  offset: usize,
  limit: usize,
) -> (Vec<UserActivity>, Option<String>) {
  entries.sort_by_cached_key(place);
  let more = entries.len() > offset.saturating_add(limit);
  let items: Vec<_> = entries.into_iter().skip(offset).take(limit).collect();
  let next = items
    .last()
    .filter(|_| more)
    .map(|last| Cursor::of(last).write());
  (items, next)
}

impl Directory {
  /// A page of what happened with `username`. Each kind is read from the cursor on, one entry
  /// more than the page and what it skips need, so the merged page is whole and says whether
  /// another follows.
  pub(crate) async fn activity(
    &self,
    username: &str,
    query: UserActivityQuery,
  ) -> Result<UserActivityPage, ServiceError> {
    let zone = match &query.time_zone {
      Some(name) => name
        .parse::<Tz>()
        .map_err(|_| ServiceError::bad_request(format!("Unknown time zone '{name}'")))?,
      None => Tz::UTC,
    };
    let cursor = query
      .before
      .as_deref()
      .map(|text| {
        Cursor::read(text)
          .ok_or_else(|| ServiceError::bad_request("'before' is not the 'next' of a page"))
      })
      .transpose()?;
    let before = |kind| cursor.as_ref().map(|cursor| cursor.before(kind));
    let want = query
      .offset
      .saturating_add(u64::from(query.limit))
      .saturating_add(1);
    let (blocks, times, transfers) = tokio::try_join!(
      self.event_log.about(
        username,
        &[EventType::UserBlocked, EventType::UserUnblocked],
        before(BLOCKS),
        want,
      ),
      (self.messaging.times)(username),
      transfers::latest(&self.transfers, username, before(TRANSFERS), want),
    )
    .map_err(ServiceError::internal)?;
    let days = message_days(&times, zone);
    let total = blocks.total + days.len() as u64 + transfers.total;
    let from = before(MESSAGES);
    // a page is at most 500 entries, and a skip past what memory holds is past every entry
    let skip = usize::try_from(query.offset).unwrap_or(usize::MAX);
    let wanted = skip.saturating_add(query.limit as usize).saturating_add(1);
    let entries = blocks
      .items
      .into_iter()
      .filter_map(block_entry)
      .chain(
        days
          .into_iter()
          .filter(|day| {
            let (Reverse(at), _, id) = place(day);
            from.as_ref().is_none_or(|from| from.holds(at, &id))
          })
          .take(wanted),
      )
      .chain(transfers.items.into_iter().map(transfer_entry))
      .collect();
    let (items, next) = page(entries, skip, query.limit as usize);
    Ok(UserActivityPage { items, total, next })
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::events::UnblockReason;
  use api_types::transfers::{TransferDirection, TransferOutcome, TransferStates};

  fn at(minute: i64) -> DateTime<Utc> {
    "2026-01-01T00:00:00Z".parse::<DateTime<Utc>>().unwrap() + chrono::Duration::minutes(minute)
  }

  fn transfer(id: u128, minute: i64) -> UserActivity {
    UserActivity {
      at: at(minute),
      what: UserActivityKind::Transfer {
        id: format!("{id:032x}").parse().unwrap(),
        direction: TransferDirection::Download,
        filename: "@@a\\b.flac".to_string(),
        state: TransferStates::Completed(TransferOutcome::Succeeded),
        exception: None,
      },
    }
  }

  fn unblock(id: u128, minute: i64) -> UserActivity {
    UserActivity {
      at: at(minute),
      what: UserActivityKind::Unblocked {
        id: format!("{id:032x}").parse().unwrap(),
        reason: UnblockReason::Expired,
        by: None,
      },
    }
  }

  #[test]
  fn a_page_holds_its_place_among_every_kind_and_says_whether_another_follows() {
    // transfers at even minutes, unblocks at odd ones, and one of each at minute 20
    let mut entries: Vec<_> = (0..10)
      .map(|n| transfer(n, 2 * i64::try_from(n).unwrap()))
      .collect();
    entries.extend((0..10).map(|n| unblock(100 + n, 2 * i64::try_from(n).unwrap() + 1)));
    entries.extend([transfer(51, 20), transfer(50, 20), unblock(150, 20)]);
    let minutes = |items: &[UserActivity]| -> Vec<i64> {
      items.iter().map(|e| (e.at - at(0)).num_minutes()).collect()
    };

    let (first, next) = page(entries.clone(), 0, 4);
    assert_eq!(
      first[..3],
      [unblock(150, 20), transfer(50, 20), transfer(51, 20)],
      "at one time the unblock comes first, then the transfers by id"
    );
    assert_eq!(minutes(&first), [20, 20, 20, 19]);
    assert_eq!(Cursor::read(&next.unwrap()), Some(Cursor::of(&first[3])));

    let (deep, next) = page(entries.clone(), 20, 4);
    assert_eq!(minutes(&deep), [2, 1, 0]);
    assert_eq!(next, None, "nothing is left after the last page");
    let (whole, next) = page(entries, 19, 4);
    assert_eq!(minutes(&whole), [3, 2, 1, 0]);
    assert_eq!(next, None, "nor after a page that ends with the last entry");
  }

  #[test]
  fn a_cursor_starts_each_kind_after_its_entry() {
    let cursor = Cursor::of(&UserActivity {
      at: at(5),
      what: UserActivityKind::Messages {
        day: "2026-01-01".parse().unwrap(),
        count: 2,
      },
    });
    let ties = |kind| cursor.before(kind).ties;
    assert_eq!(
      ties(BLOCKS),
      Ties::None,
      "the blocks of that time came before"
    );
    assert_eq!(ties(MESSAGES), Ties::After("2026-01-01".to_string()));
    assert_eq!(
      ties(TRANSFERS),
      Ties::All,
      "its transfers are still to come"
    );
    assert_eq!(Cursor::read("yesterday"), None);
  }

  #[test]
  fn messages_are_counted_by_the_days_of_the_zone() {
    let time = |text: &str| text.parse::<DateTime<Utc>>().unwrap();
    // newest first, as the conversation is read
    let times = [
      time("2026-03-11T08:00:00Z"),
      time("2026-03-11T06:59:00Z"),
      time("2026-03-10T23:00:00Z"),
      time("2026-03-10T07:00:00Z"),
    ];
    let days = |zone| -> Vec<_> {
      message_days(&times, zone)
        .into_iter()
        .map(|entry| match entry.what {
          UserActivityKind::Messages { day, count } => (day.to_string(), count, entry.at),
          other => panic!("not a day of messages: {other:?}"),
        })
        .collect()
    };
    assert_eq!(
      days(Tz::UTC),
      [
        ("2026-03-11".to_string(), 2, times[0]),
        ("2026-03-10".to_string(), 2, times[2]),
      ]
    );
    // seven hours behind: the day turns at 07:00 UTC
    assert_eq!(
      days(Tz::America__Los_Angeles),
      [
        ("2026-03-11".to_string(), 1, times[0]),
        ("2026-03-10".to_string(), 3, times[1]),
      ]
    );
  }
}
