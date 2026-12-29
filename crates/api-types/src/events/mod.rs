//! Events: the record of something that happened, as the event log stores it, scripts receive
//! it and `events.raised` frames carry it, with the data of every event type and the query of
//! the event log.

mod data;

pub use data::*;

use std::borrow::Cow;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

/// Declares the event catalog once: `EventType` with a variant per type and `Event` with the
/// same variants carrying their data, each under the name it is written as, so a type name and
/// its data cannot drift apart.
macro_rules! event_catalog {
  ($($(#[$doc:meta])* $name:ident($data:ty) = $wire:tt,)*) => {
    /// What kind of event something is, written and read as its name.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, ToSchema)]
    pub enum EventType {
      $($(#[$doc])* #[serde(rename = $wire)] $name,)*
    }

    /// An event's type with its data, written as `type` and a `data` object.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
    #[serde(tag = "type", content = "data")]
    pub enum Event {
      $($(#[$doc])* #[serde(rename = $wire)] $name($data),)*
    }

    impl EventType {
      /// Every event type, in catalog order.
      pub const ALL: &'static [EventType] = &[$(EventType::$name,)*];

      /// The type's name as it is written, such as `downloadFileComplete`.
      pub fn name(self) -> &'static str {
        match self {
          $(EventType::$name => $wire,)*
        }
      }
    }

    impl Event {
      /// The event's type.
      pub fn event_type(&self) -> EventType {
        match self {
          $(Event::$name(_) => EventType::$name,)*
        }
      }
    }
  };
}

event_catalog! {
  /// a download succeeded and its file was moved into the downloads directory
  DownloadFileComplete(DownloadFileComplete) = "downloadFileComplete",
  /// the last pending download from a user in one remote directory succeeded
  DownloadDirectoryComplete(DownloadDirectoryComplete) = "downloadDirectoryComplete",
  /// an upload succeeded
  UploadFileComplete(UploadFileComplete) = "uploadFileComplete",
  /// a private message arrived, or the server delivered an unacknowledged one again
  PrivateMessageReceived(PrivateMessageReceived) = "privateMessageReceived",
  /// a message was said in a room we are in, our own included
  RoomMessageReceived(RoomMessageReceivedEvent) = "roomMessageReceived",
  /// a user was blocked
  UserBlocked(UserBlocked) = "userBlocked",
  /// a user's block was removed or expired
  UserUnblocked(UserUnblocked) = "userUnblocked",
  /// a buddy we asked to be told about came online, went away or went offline
  BuddyPresenceChanged(BuddyPresenceChanged) = "buddyPresenceChanged",
  /// an API token was created
  TokenCreated(TokenChanged) = "tokenCreated",
  /// an API token was revoked
  TokenRevoked(TokenChanged) = "tokenRevoked",
  /// someone signed in and got a browser session
  SessionCreated(SessionCreated) = "sessionCreated",
  /// a browser session ended before it expired, or expired
  SessionRevoked(SessionRevoked) = "sessionRevoked",
  /// a sign-in was refused
  LoginFailed(LoginFailed) = "loginFailed",
  /// an audio analysis the user asked for finished
  FileAnalysisComplete(FileAnalysisComplete) = "fileAnalysisComplete",
  /// a download failed for good, or its file could not be moved into the downloads directory
  DownloadFileFailed(DownloadFileFailed) = "downloadFileFailed",
  /// a script ran for an event; never delivered to scripts
  ScriptRunCompleted(ScriptRunCompleted) = "scriptRunCompleted",
  /// the connection to the Soulseek server is up, before login
  SoulseekClientConnected(NoFields) = "soulseekClientConnected",
  /// the connection to the Soulseek server was lost or closed
  SoulseekClientDisconnected(SoulseekClientDisconnected) = "soulseekClientDisconnected",
  /// a relay agent logged in to this controller
  RelayAgentConnected(RelayAgentConnected) = "relayAgentConnected",
  /// a relay agent's socket closed
  RelayAgentDisconnected(RelayAgentDisconnected) = "relayAgentDisconnected",
  /// a relay agent's shares were loaded
  RelayAgentSharesUpdated(RelayAgentSharesUpdated) = "relayAgentSharesUpdated",
  /// a job ended: a download job, a share scan, an analysis or a maintenance run that is listed
  JobFinished(JobFinished) = "jobFinished",
  /// a test event with no fields, for trying scripts
  Noop(NoFields) = "noop",
}

impl std::str::FromStr for EventType {
  type Err = String;

  /// Reads a type name.
  fn from_str(text: &str) -> Result<Self, String> {
    Self::ALL
      .iter()
      .copied()
      .find(|kind| kind.name() == text)
      .ok_or_else(|| {
        let names = Self::ALL.iter().map(|kind| kind.name()).collect::<Vec<_>>();
        format!(
          "Unknown event type '{text}'. It must be one of: {}.",
          names.join(", ")
        )
      })
  }
}

impl<'de> Deserialize<'de> for EventType {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let text = <Cow<'de, str>>::deserialize(deserializer)?;
    text.parse().map_err(serde::de::Error::custom)
  }
}

/// One event as the event log keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct EventRecord {
  /// unique per event; consumers drop repeats by it
  pub id: Uuid,
  /// when it happened, which for a finished transfer is when the transfer ended
  pub raised_at: DateTime<Utc>,
  /// its type and data
  #[serde(flatten)]
  pub event: Event,
}

/// What a sample event is made up with, the body of `POST /events/{type}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SampleEvent {
  /// the text every text of the sample starts with, which may be empty
  #[schema(example = "x")]
  pub prefix: String,
}

/// The query of `GET /events`, which lists the event log newest first, or oldest first from
/// `since`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct EventsQuery {
  /// how many matching events to skip, 0 when left out
  #[serde(default)]
  pub offset: u64,
  /// how many events the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
  /// only events of these types: comma-separated names; every type when left out
  #[serde(
    default,
    rename = "type",
    deserialize_with = "event_types",
    serialize_with = "write_event_types"
  )]
  #[param(value_type = Option<String>, example = "downloadFileComplete,downloadFileFailed")]
  pub types: Vec<EventType>,
  /// only events whose data has this `username`
  #[serde(default)]
  pub username: Option<String>,
  /// only events at or after this time, oldest first
  #[serde(default)]
  pub since: Option<DateTime<Utc>>,
  /// only events before this time, newest first
  #[serde(default)]
  pub before: Option<DateTime<Utc>>,
}

/// Reads a comma-separated list of event type names, skipping empty entries.
fn event_types<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<EventType>, D::Error> {
  let text = <Cow<'de, str>>::deserialize(deserializer)?;
  text
    .split(',')
    .map(str::trim)
    .filter(|name| !name.is_empty())
    .map(str::parse)
    .collect::<Result<_, _>>()
    .map_err(serde::de::Error::custom)
}

/// Writes event types as the comma-separated list `event_types` reads.
fn write_event_types<S: serde::Serializer>(
  types: &[EventType],
  serializer: S,
) -> Result<S::Ok, S::Error> {
  let names = types.iter().map(|kind| kind.name()).collect::<Vec<_>>();
  serializer.serialize_str(&names.join(","))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn event_type_names_are_written_and_read_as_named() {
    for &kind in EventType::ALL {
      let json = serde_json::to_string(&kind).unwrap();
      assert_eq!(json, format!("\"{}\"", kind.name()));
      assert_eq!(serde_json::from_str::<EventType>(&json).unwrap(), kind);
    }
    assert_eq!(
      EventType::DownloadFileComplete.name(),
      "downloadFileComplete"
    );
    let error = serde_json::from_str::<EventType>("\"DownloadFileComplete\"").unwrap_err();
    assert!(
      error
        .to_string()
        .contains("Unknown event type 'DownloadFileComplete'")
    );
  }

  #[test]
  fn events_query_reads_a_comma_separated_type_list() {
    let query: EventsQuery =
      serde_json::from_str(r#"{"type":"downloadFileComplete, downloadFileFailed,"}"#).unwrap();
    assert_eq!(
      query.types,
      [
        EventType::DownloadFileComplete,
        EventType::DownloadFileFailed
      ]
    );
    assert_eq!(query.limit, crate::paging::LIMIT);
    assert_eq!(
      serde_json::to_value(&query).unwrap()["type"],
      "downloadFileComplete,downloadFileFailed"
    );
    assert!(serde_json::from_str::<EventsQuery>(r#"{"type":"Bogus"}"#).is_err());
    let all: EventsQuery = serde_json::from_str("{}").unwrap();
    assert!(all.types.is_empty());
  }

  #[test]
  fn an_event_is_tagged_with_its_type_name() {
    let event = Event::Noop(NoFields { version: 0 });
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(json["type"], EventType::Noop.name());
    assert_eq!(serde_json::from_value::<Event>(json).unwrap(), event);
  }
}
