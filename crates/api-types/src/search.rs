//! Searches we start on the network: the search record, its state, the responses peers send,
//! the files in them, and the bodies and queries of the search calls.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use soulseek_client::soulseek_proto;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, OneOfBuilder, Schema, Type};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::transfers::SortOrder;

// the `#[schema(maximum = 10000)]` of `responseLimit` repeats this, since utoipa takes only a
// literal
/// The most responses a search may wait for.
pub const RESPONSE_LIMIT_MAX: u32 = 10_000;

// the `#[schema(maximum = 1000000)]` of `fileLimit` repeats this, since utoipa takes only a
// literal
/// The most unlocked files a search may wait for.
pub const FILE_LIMIT_MAX: u32 = 1_000_000;

/// The state of a search: `"requested"`, `"queued"`, `"inProgress"`, and once it is over its
/// outcome, such as `"timedOut"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchState {
  /// the record exists and the request is not sent yet
  Requested,
  /// waiting for one of the searches that may run at once to finish
  Queued,
  /// the request is being written to the server or was, and responses are accepted
  InProgress,
  /// finished; the responses are stored by the time a search is written in this state
  Completed(SearchOutcome),
}

/// How a search finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchOutcome {
  /// canceled here
  Canceled,
  /// no response was accepted for the search's timeout
  TimedOut,
  /// the response limit was reached
  ResponseLimitReached,
  /// the file limit was reached
  FileLimitReached,
  /// the request could not be sent, or the search failed
  Errored,
}

impl SearchState {
  /// every state, in the order a search goes through them
  pub const ALL: [Self; 8] = [
    Self::Requested,
    Self::Queued,
    Self::InProgress,
    Self::Completed(SearchOutcome::Canceled),
    Self::Completed(SearchOutcome::TimedOut),
    Self::Completed(SearchOutcome::ResponseLimitReached),
    Self::Completed(SearchOutcome::FileLimitReached),
    Self::Completed(SearchOutcome::Errored),
  ];

  /// The state as it is written.
  pub fn as_str(self) -> &'static str {
    match self {
      Self::Requested => "requested",
      Self::Queued => "queued",
      Self::InProgress => "inProgress",
      Self::Completed(SearchOutcome::Canceled) => "canceled",
      Self::Completed(SearchOutcome::TimedOut) => "timedOut",
      Self::Completed(SearchOutcome::ResponseLimitReached) => "responseLimitReached",
      Self::Completed(SearchOutcome::FileLimitReached) => "fileLimitReached",
      Self::Completed(SearchOutcome::Errored) => "errored",
    }
  }

  /// the search is over and its responses are stored
  pub fn is_complete(self) -> bool {
    matches!(self, Self::Completed(_))
  }
}

impl std::fmt::Display for SearchState {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.write_str(self.as_str())
  }
}

impl Serialize for SearchState {
  fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(self.as_str())
  }
}

impl<'de> Deserialize<'de> for SearchState {
  fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let text = <std::borrow::Cow<'de, str>>::deserialize(deserializer)?;
    Self::ALL
      .into_iter()
      .find(|state| state.as_str() == text)
      .ok_or_else(|| serde::de::Error::custom(format!("`{text}` is not a search state")))
  }
}

impl utoipa::PartialSchema for SearchState {
  fn schema() -> RefOr<Schema> {
    ObjectBuilder::new()
      .schema_type(Type::String)
      .description(Some("The state of a search"))
      .enum_values(Some(Self::ALL.map(Self::as_str)))
      .into()
  }
}

impl ToSchema for SearchState {}

/// Where a search is sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SearchScopeType {
  /// the whole network, through the server and the distributed tree
  #[default]
  Network,
  /// only the users named in `subjects`
  User,
  /// only the members of the room named in `subjects`
  Room,
  /// only the members of the rooms named in `subjects`, which are rooms we are in; every room
  /// we are in when `subjects` is empty, filled in when the search starts
  Rooms,
  /// only our buddies who are online when the search starts, whom `subjects` names once it
  /// started
  Buddies,
  /// the network, as a wishlist search
  Wishlist,
}

/// Where a search is sent and to whom.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchScope {
  /// the kind of scope
  #[serde(rename = "type")]
  pub scope_type: SearchScopeType,
  /// the usernames for `user` and `buddies`, the room names for `room` and `rooms`, empty
  /// otherwise
  #[serde(default)]
  pub subjects: Vec<String>,
}

/// One search we started, as `GET /searches` lists it and the `search.*` frames carry it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Search {
  /// the search's id, chosen by the client or generated
  pub id: Uuid,
  /// the text sent to the network: the terms joined by single spaces, then each exclusion
  /// with a leading `-`
  #[schema(example = "pink floyd animals -live")]
  pub search_text: String,
  /// the token that ties the peers' responses to this search
  pub token: u32,
  /// where the search was sent
  pub scope: SearchScope,
  /// where the search is
  pub state: SearchState,
  /// when the record was created
  pub started_at: DateTime<Utc>,
  /// when the search finished, null while it runs
  pub ended_at: Option<DateTime<Utc>>,
  /// responses accepted so far
  pub response_count: u32,
  /// unlocked files over the accepted responses
  pub file_count: u32,
  /// locked files over the accepted responses
  pub locked_file_count: u32,
  /// how many bytes the stored responses take, 0 until the search finished
  pub response_bytes: u64,
  /// the accepted responses; null in lists and frames and unless asked for
  pub responses: Option<Vec<SearchResponse>>,
}

fn default_search_timeout() -> String {
  "15s".to_string()
}

fn default_response_limit() -> u32 {
  250
}

fn default_file_limit() -> u32 {
  25_000
}

fn default_true() -> bool {
  true
}

fn default_minimum_response_file_count() -> u32 {
  1
}

/// Starts a search, the body of `POST /searches`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
  /// the id to give the search, so the client can show it before the reply arrives; a new id
  /// when null
  #[serde(default)]
  pub id: Option<Uuid>,
  /// what to search for: whitespace-separated terms, a term starting with `-` excludes
  #[schema(example = "pink floyd animals -live")]
  pub search_text: String,
  /// the search completes after this long without an accepted response: a duration of at
  /// least a second, such as `"15s"` or `"1m 30s"`
  #[serde(default = "default_search_timeout")]
  #[schema(default = default_search_timeout, example = "15s")]
  pub search_timeout: String,
  /// the search completes once this many responses were accepted, from 1 to 10000
  #[serde(default = "default_response_limit")]
  #[schema(default = 250, minimum = 1, maximum = 10000)]
  pub response_limit: u32,
  /// the search completes once the accepted responses hold this many unlocked files, from 1
  /// to 1000000
  #[serde(default = "default_file_limit")]
  #[schema(default = 25000, minimum = 1, maximum = 1000000)]
  pub file_limit: u32,
  /// whether the three response filters below apply; when false every response is accepted
  #[serde(default = "default_true")]
  #[schema(default = true)]
  pub filter_responses: bool,
  /// responses with fewer files, locked ones included, are dropped
  #[serde(default = "default_minimum_response_file_count")]
  #[schema(default = 1)]
  pub minimum_response_file_count: u32,
  /// responses from peers whose upload queue is at least this long are dropped; null for no
  /// limit
  #[serde(default)]
  pub maximum_peer_queue_length: Option<u32>,
  /// responses from peers reporting a lower upload speed, in bytes per second, are dropped
  #[serde(default)]
  pub minimum_peer_upload_speed: u32,
  /// where to send the search, the whole network when left out
  #[serde(default)]
  pub scope: SearchScope,
}

/// One peer's answer to a search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponse {
  /// the peer that answered
  pub username: String,
  /// the peer's country as ISO 3166-1 alpha-2, from the server, else from the country
  /// database when their address is known; null when neither says
  #[schema(example = "NL")]
  pub country: Option<String>,
  /// the search's token, as the peer echoed it
  pub token: u32,
  /// the peer has an upload slot free
  pub has_free_upload_slot: bool,
  /// the peer's average upload speed in bytes per second, as it reports it
  pub upload_speed: u32,
  /// how many uploads the peer has queued, as it reports it; null when it sent -1, as some
  /// clients do for a length they don't know
  pub queue_length: Option<u32>,
  /// how many files are in `files`
  pub file_count: u32,
  /// the matching files we may download
  pub files: Vec<File>,
  /// how many files are in `lockedFiles`
  pub locked_file_count: u32,
  /// the matching files the peer shares only with some users
  pub locked_files: Vec<File>,
}

/// A file a peer shares, as a search response, a browse or a folder listing carries it. The
/// named attribute fields are taken from `attributes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct File {
  /// the code byte the peer sent, 1 in practice
  pub code: u8,
  /// the full remote path in a search response, the bare name in a browse or folder listing,
  /// with the peer's separators kept exactly
  #[schema(example = "@@abcd\\Music\\Pink Floyd\\Animals\\01 Dogs.flac")]
  pub filename: String,
  /// in bytes
  pub size: u64,
  /// the extension as the peer sent it, often empty
  pub extension: String,
  /// kbit/s, null when the peer did not say
  pub bit_rate: Option<u32>,
  /// the duration in whole seconds, null when the peer did not say
  ///
  /// Reading also takes `length`, the name search responses kept in `search.db` hold in
  /// compressed JSON, which no SQL migration can rewrite.
  #[serde(alias = "length")]
  pub duration_seconds: Option<u32>,
  /// whether the bit rate varies, null when the peer did not say
  pub is_variable_bit_rate: Option<bool>,
  /// Hz, null when the peer did not say
  pub sample_rate: Option<u32>,
  /// bits per sample, null when the peer did not say
  pub bit_depth: Option<u32>,
  /// the file is in a locked list
  pub is_locked: bool,
  /// the size does not fit the duration and the declared format; null when it fits, when
  /// there is too little to tell, and outside search responses
  pub suspect: Option<SuspectHint>,
  /// how many attributes the peer sent, unknown types included
  pub attribute_count: u32,
  /// the attributes in the order the peer sent them
  pub attributes: Vec<FileAttribute>,
}

/// A file as a peer listed it, its named attributes read from the list, not locked and with no
/// hint.
impl From<soulseek_proto::peer::File> for File {
  fn from(file: soulseek_proto::peer::File) -> Self {
    let (bit_rate, length) = (file.bit_rate(), file.length());
    let (is_variable_bit_rate, sample_rate, bit_depth) = (
      file.is_variable_bit_rate(),
      file.sample_rate(),
      file.bit_depth(),
    );
    let attributes: Vec<FileAttribute> = file.attributes.into_iter().map(Into::into).collect();
    Self {
      code: file.code,
      bit_rate,
      duration_seconds: length,
      is_variable_bit_rate,
      sample_rate,
      bit_depth,
      attribute_count: u32::try_from(attributes.len()).unwrap_or(u32::MAX),
      filename: file.filename.as_str().to_string(),
      size: file.size,
      extension: file.extension,
      is_locked: false,
      suspect: None,
      attributes,
    }
  }
}

/// A hint that a file's size is too small for its duration and declared format, such as a
/// "320 kbps" MP3 whose size works out to 128 kbps. A reason to look twice at the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SuspectHint {
  /// which rule flagged the file
  pub reason: SuspectReason,
  /// the bit rate the size and duration work out to, kbit/s rounded down
  pub implied_kbps: u32,
  /// the bit rate the format or the declared bit rate leads one to expect, kbit/s
  pub expected_kbps: u32,
}

/// Which rule flagged a file as suspect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SuspectReason {
  /// a lossy file is well below the bit rate it declares
  BelowDeclaredBitrate,
  /// a lossless file is no bigger than a lossy one would be
  LossySizedLossless,
}

/// One typed value of a shared file, such as its bit rate or duration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FileAttribute {
  /// what the value is
  #[serde(rename = "type")]
  pub attribute_type: FileAttributeType,
  /// the value, in the type's unit
  pub value: u32,
}

impl From<soulseek_proto::peer::FileAttribute> for FileAttribute {
  fn from(attribute: soulseek_proto::peer::FileAttribute) -> Self {
    Self {
      attribute_type: attribute.attribute_type.into(),
      value: attribute.value,
    }
  }
}

/// What a file attribute's value is, written as its name, or as the bare type number for a
/// type this client does not know.
///
/// Reading also takes the PascalCase names: search responses kept in `search.db` hold them in
/// compressed JSON, which no SQL migration can rewrite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileAttributeType {
  /// kbit/s
  #[serde(alias = "BitRate")]
  BitRate,
  /// the duration in whole seconds
  #[serde(alias = "Length")]
  Length,
  /// 1 when the bit rate varies, else 0
  #[serde(alias = "VariableBitRate")]
  VariableBitRate,
  /// Hz
  #[serde(alias = "SampleRate")]
  SampleRate,
  /// bits per sample
  #[serde(alias = "BitDepth")]
  BitDepth,
  /// a type number this client does not know
  #[serde(untagged)]
  Unknown(u32),
}

impl From<soulseek_proto::FileAttributeType> for FileAttributeType {
  fn from(attribute_type: soulseek_proto::FileAttributeType) -> Self {
    use soulseek_proto::FileAttributeType as Proto;
    match attribute_type {
      Proto::BitRate => Self::BitRate,
      Proto::Duration => Self::Length,
      Proto::VariableBitRate => Self::VariableBitRate,
      Proto::SampleRate => Self::SampleRate,
      Proto::BitDepth => Self::BitDepth,
      Proto::Unknown(code) => Self::Unknown(code),
    }
  }
}

// utoipa does not read `#[serde(untagged)]` on a single variant, so the schema is written here
impl utoipa::PartialSchema for FileAttributeType {
  fn schema() -> RefOr<Schema> {
    OneOfBuilder::new()
      .description(Some(
        "the attribute type's name, or its number when the type is not known",
      ))
      .item(
        ObjectBuilder::new()
          .schema_type(Type::String)
          .enum_values(Some([
            "bitRate",
            "length",
            "variableBitRate",
            "sampleRate",
            "bitDepth",
          ])),
      )
      .item(
        ObjectBuilder::new()
          .schema_type(Type::Integer)
          .minimum(Some(0)),
      )
      .into()
  }
}

impl ToSchema for FileAttributeType {}

/// The query of `GET /searches`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SearchListQuery {
  /// the order by `startedAt`, oldest first when left out
  #[serde(default)]
  pub order: SortOrder,
}

/// The query of `GET /searches/{id}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SearchGetQuery {
  /// include the responses
  #[serde(default)]
  pub include_responses: bool,
}

/// One response accepted by a running search, the data of a `search.response` frame, sent
/// only to streams subscribed to that search.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchResponseReceived {
  /// the search the response belongs to
  pub search_id: Uuid,
  /// the response
  pub response: SearchResponse,
}

/// A saved search the wishlist runs again on the server's wishlist interval, one item a turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WishlistItem {
  /// the item's id
  pub id: Uuid,
  /// what it searches for, as typed
  #[schema(example = "boards of canada tomorrow's harvest")]
  pub search_text: String,
  /// when it was added
  pub added_at: DateTime<Utc>,
  /// when it was last searched, null until it was
  pub last_searched_at: Option<DateTime<Utc>>,
  /// the search it last ran, null until it ran one
  pub last_search_id: Option<Uuid>,
  /// how many files its last search found that it had not found before
  pub last_new_files: u32,
}

/// The body of `POST /searches/wishlist`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AddWishlistItem {
  /// what to search for
  #[schema(example = "boards of canada tomorrow's harvest")]
  pub search_text: String,
}

/// A wishlist search found files it had not found before, as a `search.wishlistFound` frame
/// carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WishlistFound {
  /// the wishlist item
  pub item_id: Uuid,
  /// what it searches for
  pub search_text: String,
  /// the search that found them
  pub search_id: Uuid,
  /// how many files are new
  pub new_files: u32,
  /// the users the new files are from, at most five
  pub usernames: Vec<String>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn file_attribute_types_are_names_or_numbers() {
    let attributes = [
      FileAttribute {
        attribute_type: FileAttributeType::Length,
        value: 245,
      },
      FileAttribute {
        attribute_type: FileAttributeType::Unknown(3),
        value: 7,
      },
    ];
    let json = r#"[{"type":"length","value":245},{"type":3,"value":7}]"#;
    assert_eq!(serde_json::to_string(&attributes).unwrap(), json);
    assert_eq!(
      serde_json::from_str::<[FileAttribute; 2]>(json).unwrap(),
      attributes
    );
    assert!(serde_json::from_str::<FileAttributeType>("\"Duration\"").is_err());
    assert_eq!(
      serde_json::from_str::<FileAttributeType>("\"VariableBitRate\"").unwrap(),
      FileAttributeType::VariableBitRate,
      "a kept search response reads back"
    );
  }

  #[test]
  fn a_kept_file_reads_its_duration_back_from_length() {
    let file = File {
      code: 1,
      filename: "a.flac".to_string(),
      size: 10,
      extension: "flac".to_string(),
      bit_rate: None,
      duration_seconds: Some(245),
      is_variable_bit_rate: None,
      sample_rate: None,
      bit_depth: None,
      is_locked: false,
      suspect: None,
      attribute_count: 0,
      attributes: Vec::new(),
    };
    let mut kept = serde_json::to_value(&file).unwrap();
    let object = kept.as_object_mut().unwrap();
    let seconds = object.remove("durationSeconds").unwrap();
    object.insert("length".to_string(), seconds);
    assert_eq!(serde_json::from_value::<File>(kept).unwrap(), file);
  }

  #[test]
  fn search_states_are_written_by_name_and_read_back() {
    let written: Vec<String> = SearchState::ALL
      .iter()
      .map(|state| serde_json::to_string(state).unwrap())
      .collect();
    assert_eq!(
      written,
      [
        "\"requested\"",
        "\"queued\"",
        "\"inProgress\"",
        "\"canceled\"",
        "\"timedOut\"",
        "\"responseLimitReached\"",
        "\"fileLimitReached\"",
        "\"errored\"",
      ]
    );
    for (state, json) in SearchState::ALL.into_iter().zip(&written) {
      assert_eq!(serde_json::from_str::<SearchState>(json).unwrap(), state);
    }
    assert!(serde_json::from_str::<SearchState>("\"completed\"").is_err());
    assert!(serde_json::from_str::<SearchState>("\"Completed, TimedOut\"").is_err());
  }
}
