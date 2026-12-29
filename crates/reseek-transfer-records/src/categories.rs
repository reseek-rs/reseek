//! The state categories as SQL conditions on the `State` column of `Transfers`, so the
//! listings, the users directory and the reports agree on what "queued" or "failed" means.

use std::fmt;
use std::sync::LazyLock;

use api_types::transfers::{TransferOutcome, TransferState, TransferStateCategory};

use super::state::in_states;

/// An SQL condition on the `State` column, built once from the states it holds.
pub struct Condition(LazyLock<String>);

impl Condition {
  const fn of(build: fn() -> String) -> Self {
    Self(LazyLock::new(build))
  }
}

impl std::ops::Deref for Condition {
  type Target = str;

  fn deref(&self) -> &str {
    &self.0
  }
}

impl fmt::Display for Condition {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self)
  }
}

/// the states `holds` holds
fn states(holds: fn(TransferState) -> bool) -> String {
  in_states(TransferState::ALL.into_iter().filter(|state| holds(*state)))
}

/// `requested`, `queuedLocally` and `queuedRemotely`.
pub static QUEUED: Condition = Condition::of(|| {
  states(|state| {
    matches!(
      state,
      TransferState::Requested | TransferState::QueuedLocally | TransferState::QueuedRemotely
    )
  })
});
/// `initializing` and `inProgress`.
pub static IN_PROGRESS: Condition = Condition::of(|| {
  states(|state| {
    matches!(
      state,
      TransferState::Initializing | TransferState::InProgress
    )
  })
});
/// Every finished state.
pub static COMPLETED: Condition = Condition::of(|| states(TransferState::is_completed));
/// `succeeded`.
pub static SUCCESSFUL: Condition =
  Condition::of(|| states(|state| state == TransferState::Completed(TransferOutcome::Succeeded)));
/// Every finished state but `succeeded`.
pub static FAILED: Condition = Condition::of(|| {
  states(|state| {
    state.is_completed() && state != TransferState::Completed(TransferOutcome::Succeeded)
  })
});
/// `timedOut`, `errored`, `rejected` and `aborted`.
pub static ERRORED: Condition = Condition::of(|| {
  states(|state| {
    matches!(
      state,
      TransferState::Completed(
        TransferOutcome::TimedOut
          | TransferOutcome::Errored
          | TransferOutcome::Rejected
          | TransferOutcome::Aborted
      )
    )
  })
});
/// `timedOut`, `errored` and `rejected`: a transfer whose peer could not be
/// reached, whose connection failed, or that the peer refused.
pub static UNDELIVERED: Condition = Condition::of(|| {
  states(|state| {
    matches!(
      state,
      TransferState::Completed(
        TransferOutcome::TimedOut | TransferOutcome::Errored | TransferOutcome::Rejected
      )
    )
  })
});
/// `canceled`.
pub static CANCELED: Condition =
  Condition::of(|| states(|state| state == TransferState::Completed(TransferOutcome::Canceled)));
/// Not finished.
pub static UNFINISHED: Condition = Condition::of(|| states(|state| !state.is_completed()));

/// The condition a category stands for.
pub fn condition(category: TransferStateCategory) -> &'static Condition {
  match category {
    TransferStateCategory::Queued => &QUEUED,
    TransferStateCategory::InProgress => &IN_PROGRESS,
    TransferStateCategory::Completed => &COMPLETED,
    TransferStateCategory::Successful => &SUCCESSFUL,
    TransferStateCategory::Failed => &FAILED,
    TransferStateCategory::Faulted => &ERRORED,
    TransferStateCategory::Canceled => &CANCELED,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::state::column;
  use rusqlite::Connection;

  #[test]
  fn each_state_falls_in_its_categories() {
    let conn = Connection::open_in_memory().unwrap();
    let matches = |state: TransferState, category: TransferStateCategory| -> bool {
      conn
        .query_row(
          &format!("SELECT {} FROM (SELECT ?1 AS State)", condition(category)),
          [column(state)],
          |row| row.get(0),
        )
        .unwrap()
    };
    use TransferOutcome as O;
    use TransferState as S;
    use TransferStateCategory as C;
    let cases: &[(TransferState, &[C])] = &[
      (S::Requested, &[C::Queued]),
      (S::QueuedLocally, &[C::Queued]),
      (S::QueuedRemotely, &[C::Queued]),
      (S::Initializing, &[C::InProgress]),
      (S::InProgress, &[C::InProgress]),
      (S::Completed(O::Succeeded), &[C::Completed, C::Successful]),
      (
        S::Completed(O::Canceled),
        &[C::Completed, C::Failed, C::Canceled],
      ),
      (
        S::Completed(O::TimedOut),
        &[C::Completed, C::Failed, C::Faulted],
      ),
      (
        S::Completed(O::Errored),
        &[C::Completed, C::Failed, C::Faulted],
      ),
      (
        S::Completed(O::Rejected),
        &[C::Completed, C::Failed, C::Faulted],
      ),
      (
        S::Completed(O::Aborted),
        &[C::Completed, C::Failed, C::Faulted],
      ),
    ];
    assert_eq!(cases.len(), TransferState::ALL.len());
    let all = [
      C::Queued,
      C::InProgress,
      C::Completed,
      C::Successful,
      C::Failed,
      C::Faulted,
      C::Canceled,
    ];
    for (state, wanted) in cases {
      for category in all {
        assert_eq!(
          matches(*state, category),
          wanted.contains(&category),
          "{state} {category:?}"
        );
      }
    }
  }
}
