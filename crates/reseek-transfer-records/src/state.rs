//! A transfer's state as the daemon keeps it, with the data that belongs to a state in it, the
//! moves the daemon may make between states, and the integer the `State` column holds for each.
//!
//! The daemon follows the client's moves, which only go forward and end in `Completed`, and
//! adds two of its own: any state but a completed one may be written again with new figures,
//! and may go back to waiting here, for a retry, a pause or a resume. Nothing leaves a
//! completed state, so a write that races a transfer which completed meanwhile is refused.

use std::fmt;

use api_types::transfers::{TransferOutcome, TransferState};
use chrono::{DateTime, Utc};

/// Where a transfer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
  /// our request was written to the peer and is not acknowledged yet
  Requested,
  /// waiting here for a slot, a retry, a resume or the enqueue throttle
  QueuedLocally {
    /// when a download waiting to be retried tries again
    next_attempt_at: Option<DateTime<Utc>>,
  },
  /// the peer acknowledged and queued us
  QueuedRemotely {
    /// the place in the peer's queue it last reported
    place_in_queue: Option<u32>,
  },
  /// accepted, the transfer connection is being made
  Initializing,
  /// bytes are flowing
  InProgress,
  /// finished, with how it ended
  Completed(TransferOutcome),
}

impl State {
  /// Waiting here, with no retry to wait for.
  pub const WAITING: Self = Self::QueuedLocally {
    next_attempt_at: None,
  };

  /// The state as the API and the database name it.
  pub fn kind(self) -> TransferState {
    match self {
      Self::Requested => TransferState::Requested,
      Self::QueuedLocally { .. } => TransferState::QueuedLocally,
      Self::QueuedRemotely { .. } => TransferState::QueuedRemotely,
      Self::Initializing => TransferState::Initializing,
      Self::InProgress => TransferState::InProgress,
      Self::Completed(outcome) => TransferState::Completed(outcome),
    }
  }

  /// The state `kind` with none of its data.
  pub fn of(kind: TransferState) -> Self {
    match kind {
      TransferState::Requested => Self::Requested,
      TransferState::QueuedLocally => Self::WAITING,
      TransferState::QueuedRemotely => Self::QueuedRemotely {
        place_in_queue: None,
      },
      TransferState::Initializing => Self::Initializing,
      TransferState::InProgress => Self::InProgress,
      TransferState::Completed(outcome) => Self::Completed(outcome),
    }
  }

  /// Whether the transfer has finished, whatever the outcome.
  pub fn is_completed(self) -> bool {
    matches!(self, Self::Completed(_))
  }
}

impl fmt::Display for State {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(self.kind().as_str())
  }
}

/// A move the state machine does not allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused {
  /// the state the transfer is in
  pub from: TransferState,
  /// the state it was to move to
  pub to: TransferState,
}

impl fmt::Display for Refused {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(
      f,
      "a transfer cannot move from {} to {}",
      self.from, self.to
    )
  }
}

impl std::error::Error for Refused {}

/// Whether a transfer in `from` may be written in `to`.
pub fn allows(from: TransferState, to: TransferState) -> bool {
  use TransferState::*;
  match (from, to) {
    (Completed(_), _) => false,
    (_, Completed(_) | QueuedLocally) => true,
    (from, to) if from == to => true,
    (QueuedLocally, Requested | Initializing)
    | (Requested, QueuedRemotely | Initializing)
    | (QueuedRemotely, Initializing)
    | (Initializing, InProgress) => true,
    _ => false,
  }
}

/// Every state a transfer may be in for it to be written in `to`.
pub fn entered_from(to: TransferState) -> impl Iterator<Item = TransferState> {
  TransferState::ALL
    .into_iter()
    .filter(move |from| allows(*from, to))
}

/// The state the client reports as `state`.
pub fn reported(state: soulseek_client::transfer::State) -> TransferState {
  use soulseek_client::transfer::{Outcome as Client, State as Reported};
  match state {
    Reported::QueuedLocally => TransferState::QueuedLocally,
    Reported::Requested => TransferState::Requested,
    Reported::QueuedRemotely => TransferState::QueuedRemotely,
    Reported::Initializing => TransferState::Initializing,
    Reported::InProgress => TransferState::InProgress,
    Reported::Completed(outcome) => TransferState::Completed(match outcome {
      Client::Succeeded => TransferOutcome::Succeeded,
      Client::Canceled => TransferOutcome::Canceled,
      Client::TimedOut => TransferOutcome::TimedOut,
      Client::Errored => TransferOutcome::Errored,
      Client::Rejected => TransferOutcome::Rejected,
      Client::Aborted => TransferOutcome::Aborted,
    }),
  }
}

/// The integer the `State` column holds for `state`: the bits of its flags, 16 for a finished
/// state with one outcome bit, 2 for a queued one with 2048 here or 4096 at the peer.
pub fn column(state: TransferState) -> u32 {
  match state {
    TransferState::Requested => 1,
    TransferState::QueuedLocally => 2 | 2048,
    TransferState::QueuedRemotely => 2 | 4096,
    TransferState::Initializing => 4,
    TransferState::InProgress => 8,
    TransferState::Completed(outcome) => {
      16 | match outcome {
        TransferOutcome::Succeeded => 32,
        TransferOutcome::Canceled => 64,
        TransferOutcome::TimedOut => 128,
        TransferOutcome::Errored => 256,
        TransferOutcome::Rejected => 512,
        TransferOutcome::Aborted => 1024,
      }
    }
  }
}

/// The state the `State` column's `value` holds.
pub fn from_column(value: u32) -> Option<TransferState> {
  TransferState::ALL
    .into_iter()
    .find(|state| column(*state) == value)
}

/// The state in the `State` column `i` of `row`.
pub fn state_at(row: &rusqlite::Row, i: usize) -> rusqlite::Result<TransferState> {
  let value = row.get::<_, u32>(i)?;
  from_column(value).ok_or_else(|| {
    rusqlite::Error::FromSqlConversionFailure(
      i,
      rusqlite::types::Type::Integer,
      format!("{value} is not a transfer state").into(),
    )
  })
}

/// An SQL condition that holds for a row of `Transfers` in one of `states`.
pub fn in_states(states: impl IntoIterator<Item = TransferState>) -> String {
  let values: Vec<String> = states
    .into_iter()
    .map(|state| column(state).to_string())
    .collect();
  format!("(State IN ({}))", values.join(", "))
}

#[cfg(test)]
mod tests {
  use super::*;
  use TransferOutcome::*;
  use TransferState::*;

  const ENDS: [TransferState; 6] = [
    Completed(Succeeded),
    Completed(Canceled),
    Completed(TimedOut),
    Completed(Errored),
    Completed(Rejected),
    Completed(Aborted),
  ];

  #[test]
  fn the_daemon_moves_forward_waits_again_or_completes_and_never_leaves_completed() {
    // every state a transfer in the first state may be written in, besides the ends
    let unended: [(TransferState, &[TransferState]); 5] = [
      (QueuedLocally, &[QueuedLocally, Requested, Initializing]),
      (
        Requested,
        &[QueuedLocally, Requested, QueuedRemotely, Initializing],
      ),
      (
        QueuedRemotely,
        &[QueuedLocally, QueuedRemotely, Initializing],
      ),
      (Initializing, &[QueuedLocally, Initializing, InProgress]),
      (InProgress, &[QueuedLocally, InProgress]),
    ];
    for from in TransferState::ALL {
      let moves = unended.iter().find(|(open, _)| *open == from);
      for to in TransferState::ALL {
        let allowed =
          moves.is_some_and(|(_, to_states)| to_states.contains(&to) || ENDS.contains(&to));
        assert_eq!(allows(from, to), allowed, "{from} to {to}");
      }
    }
  }

  #[test]
  fn every_state_has_its_own_column_value_and_reads_back() {
    let values: Vec<u32> = TransferState::ALL.into_iter().map(column).collect();
    assert_eq!(
      values,
      [1, 2050, 4098, 4, 8, 48, 80, 144, 272, 528, 1040],
      "the values rows were written with"
    );
    for state in TransferState::ALL {
      assert_eq!(from_column(column(state)), Some(state));
      assert_eq!(State::of(state).kind(), state);
    }
    for value in [0, 2, 16, 2 | 2048 | 4096, 16 | 32 | 64] {
      assert_eq!(from_column(value), None, "{value}");
    }
  }

  #[test]
  fn every_client_state_is_reported_by_the_name_and_column_the_daemon_keeps() {
    use soulseek_client::transfer::{Outcome, State as Reported};
    let rows = [
      (Reported::QueuedLocally, "queuedLocally", 2 | 2048),
      (Reported::Requested, "requested", 1),
      (Reported::QueuedRemotely, "queuedRemotely", 2 | 4096),
      (Reported::Initializing, "initializing", 4),
      (Reported::InProgress, "inProgress", 8),
      (
        Reported::Completed(Outcome::Succeeded),
        "succeeded",
        16 | 32,
      ),
      (Reported::Completed(Outcome::Canceled), "canceled", 16 | 64),
      (Reported::Completed(Outcome::TimedOut), "timedOut", 16 | 128),
      (Reported::Completed(Outcome::Errored), "errored", 16 | 256),
      (Reported::Completed(Outcome::Rejected), "rejected", 16 | 512),
      (Reported::Completed(Outcome::Aborted), "aborted", 16 | 1024),
    ];
    let named = reseek_core::testing::contract_values("TransferState");
    for (state, name, stored) in rows {
      assert_eq!(reported(state).as_str(), name, "{state:?}");
      assert_eq!(column(reported(state)), stored, "{state:?}");
      assert!(
        named.iter().any(|n| n == name),
        "{name} is not in the contract"
      );
    }
  }
}
