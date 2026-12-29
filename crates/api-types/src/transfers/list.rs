//! Listing transfers: grouped by user and remote directory, or flat and paged, and the queries
//! that choose them.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::{Transfer, TransferState, unknown};

/// One peer's transfers in one direction, grouped by remote directory, in the order the
/// transfers were first asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserTransfers {
  /// the peer
  pub username: String,
  /// the remote directories the peer's transfers are in, empty when there are none
  pub directories: Vec<DirectoryTransfers>,
}

/// The transfers of one remote directory.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryTransfers {
  /// the remote filename up to its last separator, `/` when the filename has one and `\`
  /// otherwise; empty for a filename without a separator
  #[schema(example = "@@abcde\\Music\\Artist\\Album")]
  pub directory: String,
  /// how many entries `files` has
  pub file_count: u32,
  /// the transfers, in the order they were asked for
  pub files: Vec<Transfer>,
}

/// Whether removed transfers are listed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct IncludeRemovedQuery {
  /// also list transfers that were removed
  #[serde(default)]
  pub include_removed: bool,
}

/// Which uploads the grouped upload listing holds.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UploadsQuery {
  /// also list uploads that were removed
  #[serde(default)]
  pub include_removed: bool,
  /// only uploads requested at or after this time, null for no lower bound
  pub since: Option<DateTime<Utc>>,
  /// only uploads requested before this time, null for no upper bound
  pub before: Option<DateTime<Utc>>,
}

/// Whether one transfer is returned with its state history.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct TransferQuery {
  /// fill `stateHistory`
  #[serde(default)]
  pub include_history: bool,
}

/// A named set of transfer states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferStateCategory {
  /// `requested`, `queuedLocally` and `queuedRemotely`
  Queued,
  /// `initializing` and `inProgress`
  InProgress,
  /// every finished state
  Completed,
  /// `succeeded`
  Successful,
  /// every finished state other than `succeeded`
  Failed,
  /// `timedOut`, `errored`, `rejected` and `aborted`
  Faulted,
  /// `canceled`
  Canceled,
}

impl TransferStateCategory {
  /// Every category.
  pub const ALL: [Self; 7] = [
    Self::Queued,
    Self::InProgress,
    Self::Completed,
    Self::Successful,
    Self::Failed,
    Self::Faulted,
    Self::Canceled,
  ];

  /// The category as it is written.
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Queued => "queued",
      Self::InProgress => "inProgress",
      Self::Completed => "completed",
      Self::Successful => "successful",
      Self::Failed => "failed",
      Self::Faulted => "faulted",
      Self::Canceled => "canceled",
    }
  }
}

impl std::str::FromStr for TransferStateCategory {
  type Err = String;

  fn from_str(text: &str) -> Result<Self, Self::Err> {
    Self::ALL
      .into_iter()
      .find(|category| category.as_str() == text)
      .ok_or_else(|| unknown("transfer state category", text, Self::ALL.map(Self::as_str)))
  }
}

impl Serialize for TransferStateCategory {
  fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(self.as_str())
  }
}

impl<'de> Deserialize<'de> for TransferStateCategory {
  fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let text = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
  }
}

impl utoipa::PartialSchema for TransferStateCategory {
  fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
    utoipa::openapi::ObjectBuilder::new()
      .schema_type(utoipa::openapi::schema::Type::String)
      .description(Some("A named set of transfer states."))
      .enum_values(Some(Self::ALL.map(Self::as_str)))
      .into()
  }
}

impl ToSchema for TransferStateCategory {}

/// A transfer state filter: a category name such as `"failed"`, or an exact state such as
/// `"queuedRemotely"`. A name that is both, such as `"inProgress"`, is the category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(untagged)]
pub enum TransferStateFilter {
  /// every state in the category
  Category(TransferStateCategory),
  /// exactly this state
  State(TransferState),
}

impl std::str::FromStr for TransferStateFilter {
  type Err = String;

  fn from_str(text: &str) -> Result<Self, Self::Err> {
    if let Ok(category) = text.parse() {
      return Ok(Self::Category(category));
    }
    if let Ok(state) = text.parse() {
      return Ok(Self::State(state));
    }
    let categories = TransferStateCategory::ALL.map(TransferStateCategory::as_str);
    let states = TransferState::ALL
      .map(TransferState::as_str)
      .into_iter()
      .filter(|state| !categories.contains(state));
    Err(unknown(
      "transfer state",
      text,
      categories.into_iter().chain(states),
    ))
  }
}

impl<'de> Deserialize<'de> for TransferStateFilter {
  fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let text = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
  }
}

/// What a transfer listing is sorted by: the flat one, or a user's transfers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TransferSort {
  /// when the transfer was asked for
  #[default]
  RequestedAt,
  /// when the transfer completed
  EndedAt,
  /// the peer's username
  Username,
  /// the remote filename
  Filename,
  /// the file's size
  Size,
  /// how much of the file has been transferred, as a share of its size
  Progress,
}

/// Which way a listing is sorted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SortOrder {
  /// smallest or earliest first
  #[default]
  Asc,
  /// largest or latest first
  Desc,
}

/// Which transfers a page of the flat listing holds and in what order. Ties are broken by
/// `requestedAt`, then by the order the transfers were recorded in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct TransferListQuery {
  /// only transfers in one of these states or categories, any state when empty; repeat the
  /// parameter for several. A name that is neither is refused, and the refusal names every
  /// valid one
  #[serde(default)]
  pub state: Vec<TransferStateFilter>,
  /// only transfers with this peer
  pub username: Option<String>,
  /// also list transfers that were removed
  #[serde(default)]
  pub include_removed: bool,
  /// only transfers requested at or after this time
  pub since: Option<DateTime<Utc>>,
  /// what the listing is sorted by
  #[serde(default)]
  pub sort: TransferSort,
  /// which way it is sorted
  #[serde(default)]
  pub order: SortOrder,
  /// how many matching transfers to skip
  #[serde(default)]
  pub offset: u64,
  /// how many transfers the page holds at most
  #[serde(default = "default_list_limit")]
  #[param(minimum = 1, maximum = 1000, default = default_list_limit)]
  pub limit: u32,
}

/// Returns 100, the `limit` of a flat listing that leaves it out.
fn default_list_limit() -> u32 {
  100
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::transfers::TransferOutcome;

  #[test]
  fn state_filters_read_categories_before_exact_states() {
    let read = |text: &str| serde_json::from_str::<TransferStateFilter>(text).unwrap();
    assert_eq!(
      read("\"failed\""),
      TransferStateFilter::Category(TransferStateCategory::Failed)
    );
    assert_eq!(
      read("\"inProgress\""),
      TransferStateFilter::Category(TransferStateCategory::InProgress)
    );
    assert_eq!(
      read("\"errored\""),
      TransferStateFilter::State(TransferState::Completed(TransferOutcome::Errored))
    );
    assert_eq!(
      read("\"queuedRemotely\""),
      TransferStateFilter::State(TransferState::QueuedRemotely)
    );
    assert_eq!(
      read("\"requested\""),
      TransferStateFilter::State(TransferState::Requested)
    );
    assert!(serde_json::from_str::<TransferStateFilter>("\"Failed\"").is_err());
  }

  #[test]
  fn an_unknown_state_category_or_filter_is_refused_naming_the_valid_ones() {
    let refused = [
      "x".parse::<TransferState>().unwrap_err(),
      "x".parse::<TransferStateCategory>().unwrap_err(),
      "x".parse::<TransferStateFilter>().unwrap_err(),
    ];
    assert_eq!(
      refused
        .iter()
        .map(|text| text.split_once(", expected one of `").unwrap().0)
        .collect::<Vec<_>>(),
      [
        "unknown transfer state `x`",
        "unknown transfer state category `x`",
        "unknown transfer state `x`"
      ]
    );
    assert!(refused[0].ends_with("`rejected`, `aborted`"));
    assert!(refused[1].ends_with("`faulted`, `canceled`"));
  }
}
