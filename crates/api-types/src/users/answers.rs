//! What the members of a user group, and blocked users, are told about our account in place of what
//! everyone is told.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a group sets of what its members are told, the reply of `GET /groups/{name}/answers`; for
/// `blacklisted`, what every user blocked from uploads is told. A setting that is null is taken
/// from the next group down the order the user is in that sets it, and in the end from our profile
/// and the real figures, which a blocked user gets at once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupAnswers {
  /// the profile text, its variables such as `{{user}}` as typed; empty for no text
  #[schema(example = "hi {{user}}")]
  pub description: Option<String>,
  /// the profile picture
  pub picture: Option<GroupPicture>,
  /// how many upload slots we have
  pub upload_slots: Option<Figure>,
  /// how many uploads are queued
  pub queue_length: Option<Figure>,
  /// whether an upload slot is free
  pub free_slot: Option<FreeSlot>,
  /// our upload speed in search results, in KiB/s
  pub upload_speed: Option<Figure>,
  /// the place in the upload queue of every file asked about, from 1
  pub queue_place: Option<Figure>,
  /// why a download is refused for a block, a group with no upload slots, or a daily or weekly
  /// limit, its variables as typed; empty for the built-in reason
  pub refusal_reason: Option<String>,
}

/// The profile picture a group sets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum GroupPicture {
  /// no picture is sent
  None,
  /// an image file
  File {
    /// where the picture is fetched, a URL that changes whenever the picture does; null when the
    /// file cannot be read, and no picture is sent
    #[schema(
      example = "/api/v0/groups/friends/picture?v=2cea274d0bedc39ec4ab6ba9e59ec889e3ed6fb56a1cf088a64d9b383378dc97"
    )]
    url: Option<String>,
  },
}

/// A figure a group is told, `"real"` or a whole number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
pub enum Figure {
  /// the real figure, whatever a group further down sets
  Real(RealFigure),
  /// this number, whatever the real one is
  Fixed(u32),
}

/// How the real figure is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum RealFigure {
  /// the real figure
  Real,
}

/// Whether a group is told that an upload slot is free.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FreeSlot {
  /// what is true
  Real,
  /// one is free
  Yes,
  /// none is free
  No,
}

/// A variable of the profile text and the refusal reason, written as its name in double braces,
/// such as `{{user}}`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TemplateVariable {
  /// name of the user asking
  User,
  /// their highest group
  Group,
  /// two-letter code of their country, or `unknown`
  Country,
  /// size of everything sent, such as `1.2 TiB`
  Sent,
  /// number of files sent
  FilesSent,
  /// number of users files were sent to
  PeopleSentTo,
  /// size of everything sent to the user asking
  SentToUser,
  /// number of files sent to them
  FilesSentToUser,
  /// number of shared files they see
  SharedFiles,
  /// number of shared folders they see
  SharedFolders,
  /// number of upload slots, as they are told
  Slots,
  /// whether an upload slot is free, `yes` or `no`, as they are told
  FreeSlot,
  /// number of queued uploads, as they are told
  QueueLength,
  /// date and time with its UTC offset, such as `2026-01-02 15:04 +01:00`
  Time,
}

impl TemplateVariable {
  /// The variable named `name`, without the braces, `None` when there is none.
  pub fn named(name: &str) -> Option<Self> {
    // the only error is a name that is no variable
    serde_plain::from_str(name).ok()
  }
}
