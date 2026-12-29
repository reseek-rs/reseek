//! Other users: their presence, statistics, info and address, browsing their shares, the
//! known-users directory with its profiles, and the bodies and queries of the user calls.

mod answers;
pub mod blocking;
mod country;
mod profiles;

pub use answers::*;
pub use country::*;
pub use profiles::*;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use soulseek_client::soulseek_proto;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::{ObjectBuilder, OneOfBuilder, Schema, Type};
use utoipa::{IntoParams, ToSchema};

use crate::search::File;
use crate::state::UserStatistics;

/// A user's online state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum UserPresence {
  /// not logged in
  Offline,
  /// logged in and marked away
  Away,
  /// logged in and not away
  Online,
}

impl UserPresence {
  /// The presence the server sent, or `None` for a value the protocol does not name.
  pub fn known(presence: soulseek_proto::UserPresence) -> Option<Self> {
    match presence {
      soulseek_proto::UserPresence::Offline => Some(Self::Offline),
      soulseek_proto::UserPresence::Away => Some(Self::Away),
      soulseek_proto::UserPresence::Online => Some(Self::Online),
      soulseek_proto::UserPresence::Unknown(_) => None,
    }
  }
}

/// A user's presence and privilege state as the server reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserStatus {
  /// whether the user is online, away or offline
  pub presence: UserPresence,
  /// the user holds privileges
  pub is_privileged: bool,
}

/// A user's statistics with when the server sent them, as `GET /users/{username}/statistics`
/// and the user cache return them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatisticsSnapshot {
  /// the statistics
  #[serde(flatten)]
  pub statistics: UserStatistics,
  /// when the server's reply or push arrived; statistics of a watched user go stale between
  /// presence changes
  pub updated_at: DateTime<Utc>,
}

/// What a peer says about itself, as `GET /users/{username}/info` returns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserInfo {
  /// the peer's free text, may be empty
  pub description: String,
  /// the peer sent a picture
  pub has_picture: bool,
  /// the picture's bytes as the peer sent them, base64; null without one
  pub picture: Option<String>,
  /// the peer's upload slots; null when it sent -1, as some clients do for a count they don't
  /// know
  pub upload_slots: Option<u32>,
  /// how many uploads the peer has queued; null when it sent -1
  pub queue_length: Option<u32>,
  /// the peer has an upload slot free
  pub has_free_upload_slot: bool,
  /// who may upload to the peer, null when the peer did not say
  pub upload_permitted: Option<UploadPermission>,
}

/// Who a peer lets send it files unasked.
///
/// Written as its name, or as the bare number the peer sent for one this client does not know.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UploadPermission {
  /// no one
  NoOne,
  /// everyone
  Everyone,
  /// the users in its buddy list
  Buddies,
  /// some users it permits
  Permitted,
  /// a number this client does not know
  #[serde(untagged)]
  Unknown(u32),
}

impl From<u32> for UploadPermission {
  fn from(code: u32) -> Self {
    match code {
      0 => Self::NoOne,
      1 => Self::Everyone,
      2 => Self::Buddies,
      3 => Self::Permitted,
      code => Self::Unknown(code),
    }
  }
}

// utoipa does not read `#[serde(untagged)]` on a single variant, so the schema is written here
impl utoipa::PartialSchema for UploadPermission {
  fn schema() -> RefOr<Schema> {
    OneOfBuilder::new()
      .description(Some(
        "who may upload, or the number the peer sent when it is not known",
      ))
      .item(
        ObjectBuilder::new()
          .schema_type(Type::String)
          .enum_values(Some(["noOne", "everyone", "buddies", "permitted"])),
      )
      .item(
        ObjectBuilder::new()
          .schema_type(Type::Integer)
          .minimum(Some(0)),
      )
      .into()
  }
}

impl ToSchema for UploadPermission {}

/// The address a user's client listens on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserEndpoint {
  /// the IPv4 address, dotted
  #[schema(example = "203.0.113.9")]
  pub address: String,
  /// the listen port
  #[schema(example = 2234)]
  pub port: u16,
  /// the obfuscation type the server reported, 0 for none and 1 for rotated; null when it
  /// sent none. Shown for diagnostics, never dialed
  pub obfuscation_type: Option<u32>,
  /// the obfuscated listen port, null when the server sent none
  pub obfuscated_port: Option<u16>,
}

/// An address and port, with no obfuscation known: the client keeps only those of a user.
impl From<std::net::SocketAddr> for UserEndpoint {
  fn from(endpoint: std::net::SocketAddr) -> Self {
    Self {
      address: endpoint.ip().to_string(),
      port: endpoint.port(),
      obfuscation_type: None,
      obfuscated_port: None,
    }
  }
}

/// How far the running browse of a user has received its reply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowseProgress {
  /// the user being browsed
  pub username: String,
  /// bytes of the reply received
  pub bytes_transferred: u64,
  /// bytes of the reply still to come
  pub bytes_remaining: u64,
  /// how much of the reply arrived, from 0 to 100
  pub percent_complete: f64,
  /// the size of the whole reply in bytes
  pub size: u64,
}

/// A user's whole share listing, as `GET /users/{username}/browse` returns it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BrowseResponse {
  /// the directories we may download from, in the peer's order, each subdirectory its own
  /// entry
  pub directories: Vec<Directory>,
  /// how many entries `directories` has
  pub directory_count: u32,
  /// the directories the peer shares only with some users
  pub locked_directories: Vec<Directory>,
  /// how many entries `lockedDirectories` has
  pub locked_directory_count: u32,
}

/// A shared directory and the files directly in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
  /// the full remote path with the peer's separators kept exactly; send it back unchanged
  #[schema(example = "@@abcd\\Music\\Pink Floyd\\Animals")]
  pub name: String,
  /// how many entries `files` has
  pub file_count: u32,
  /// the files, each `filename` the bare name
  pub files: Vec<File>,
}

/// A directory as a peer listed it.
impl From<soulseek_proto::peer::Directory> for Directory {
  fn from(directory: soulseek_proto::peer::Directory) -> Self {
    let files: Vec<File> = directory.files.into_iter().map(File::from).collect();
    Self {
      name: directory.name.as_str().to_string(),
      file_count: u32::try_from(files.len()).unwrap_or(u32::MAX),
      files,
    }
  }
}

/// Asks a user for the contents of one directory, the body of
/// `POST /users/{username}/directory`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryRequest {
  /// the directory's `name` exactly as a browse or search response gave it
  #[schema(example = "@@abcd\\Music\\Pink Floyd\\Animals")]
  pub directory: String,
}

/// A user the in-memory user cache holds, as `GET /user-cache` lists it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CachedUser {
  /// the user
  pub username: String,
  /// the last statistics fetched or pushed, null before any
  pub statistics: Option<StatisticsSnapshot>,
  /// the last status fetched or pushed, null before any
  pub status: Option<UserStatus>,
}

/// Names a user by query parameter instead of by path segment, for usernames such as `.` and
/// `..` that a path cannot carry. When present it wins over the path's username.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UsernameQuery {
  /// the username exactly, for one a path segment cannot carry such as `..`. It wins over the
  /// path's, which can then be any placeholder
  pub username: Option<String>,
}

/// Days of our privileges to give a user, the body of `POST /users/{username}/privileges`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrivilegesGift {
  /// whole days, at least one and at most the days we have left
  #[schema(example = 7, minimum = 1)]
  pub days: u32,
}

#[cfg(test)]
mod tests {
  use super::UploadPermission;

  #[test]
  fn upload_permissions_are_names_or_numbers() {
    let written: Vec<String> = [0, 1, 2, 3, 9]
      .map(UploadPermission::from)
      .iter()
      .map(|permission| serde_json::to_string(permission).unwrap())
      .collect();
    assert_eq!(
      written,
      [
        "\"noOne\"",
        "\"everyone\"",
        "\"buddies\"",
        "\"permitted\"",
        "9"
      ]
    );
    assert_eq!(
      serde_json::from_str::<UploadPermission>("9").unwrap(),
      UploadPermission::Unknown(9)
    );
  }
}
