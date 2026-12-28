//! Our own profile: the text and picture other users are sent when they ask for our user info,
//! and what we like and hate.

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::options::OptionSource;

/// The query a picture URL carries, ours or another user's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PictureVersion {
  /// the picture's tag, so the URL changes whenever the picture does and a cached copy is never
  /// stale; the server does not read it
  pub v: Option<String>,
}

/// Where the text, the picture and the interests of our profile come from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSources {
  /// the layer that sets `soulseek.description`
  pub description: OptionSource,
  /// the layer that sets `soulseek.picture`
  pub picture: OptionSource,
  /// the layer that sets `soulseek.interests.liked`
  pub liked: OptionSource,
  /// the layer that sets `soulseek.interests.hated`
  pub hated: OptionSource,
}

/// Our profile as a user asking for our user info is sent it now, with what we like and hate
/// and where each comes from. The reply of `GET /profile`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct OwnProfile {
  /// the profile text
  pub description: String,
  /// a picture is sent with it
  pub has_picture: bool,
  /// where the picture is fetched, a URL that changes whenever the picture does; null without one
  #[schema(
    example = "/api/v0/profile/picture?v=2cea274d0bedc39ec4ab6ba9e59ec889e3ed6fb56a1cf088a64d9b383378dc97"
  )]
  pub picture_url: Option<String>,
  /// the upload slots a user we know nothing about is told of, those of the default group
  pub upload_slots: u32,
  /// whether one of those slots is free
  pub free_upload_slot: bool,
  /// how many uploads such a user is told a new request would wait behind, 0 with a free slot
  pub queue_length: u32,
  /// what we like and hate, which the server is told
  pub interests: Interests,
  /// the layer each value comes from
  pub sources: ProfileSources,
  /// the revision of the options this was read from, which a change made from it names
  pub options_revision: String,
}

/// The group each value of a [`ProfilePreview`] comes from; null for a value of our profile, a
/// real figure and what a blocked user is told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSources {
  /// the group that sets the text
  #[schema(example = "friends")]
  pub description: Option<String>,
  /// the group that sets the picture
  pub picture: Option<String>,
  /// the group that sets the number of slots
  pub upload_slots: Option<String>,
  /// the group that sets whether a slot is free
  pub free_upload_slot: Option<String>,
  /// the group that sets the queue length
  pub queue_length: Option<String>,
}

/// Who a profile preview is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct GroupPreviewQuery {
  /// a group the made-up user is in, `privileged` among them. Repeat the parameter for
  /// several, in any order. Without one the preview is what a user in no group is sent. A group
  /// the configuration does not have is refused
  #[serde(default)]
  pub group: Vec<String>,
  /// the made-up user is blocked from everything, so their groups count for nothing
  #[serde(default)]
  pub blocked: bool,
}

/// Our profile as one user would be sent it if they asked now, the reply of
/// `GET /profile/preview/{username}` and, for a user made up, of `GET /profile/preview`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfilePreview {
  /// the user. One made up has our own username while logged in, else `user`
  #[schema(example = "alice")]
  pub username: String,
  /// the highest group they are in, `default` for a user in none and for one blocked from
  /// uploads
  #[schema(example = "friends")]
  pub group: String,
  /// they are blocked from uploads, so their groups count for nothing
  pub blocked: bool,
  /// the country the country database gives their address, as ISO 3166-1 alpha-2, which decides
  /// the groups by country; null when their address is not known or the database does not say. For
  /// a user made up, the first country of the highest group by country chosen, null without one
  #[schema(example = "DE")]
  pub country_code: Option<String>,
  /// the profile text, its variables replaced
  pub description: String,
  /// where the picture is fetched, a URL that changes whenever the picture does; null without one
  pub picture_url: Option<String>,
  /// the upload slots they are told of
  pub upload_slots: u32,
  /// whether they are told one of those slots is free
  pub free_upload_slot: bool,
  /// how many uploads they are told are queued
  pub queue_length: u32,
  /// the group each value comes from
  pub sources: PreviewSources,
}

/// The new text of our profile, the body of `PUT /profile`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileText {
  /// the text other users read, newlines kept
  pub description: String,
}

/// What a user likes and hates, each in the order listed: ours in `GET /profile` and the body of
/// `PUT /profile/interests`, another user's in the reply of `GET /users/{username}/interests`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Interests {
  /// what they like
  pub liked: Vec<String>,
  /// what they hate
  pub hated: Vec<String>,
}

/// An interest the server recommends, with its score: above zero it is recommended, higher
/// first; zero and below it is recommended against.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Recommendation {
  /// the interest
  #[schema(example = "electronic")]
  pub interest: String,
  /// the server's score for it
  pub score: i32,
}

/// Interests the server recommends and those it recommends against, each list best first. The
/// reply of `GET /interests/recommendations`, `GET /interests/popular` and
/// `GET /interests/{interest}/recommendations`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Recommendations {
  /// recommended, highest score first
  pub recommended: Vec<Recommendation>,
  /// recommended against, lowest score first
  pub unrecommended: Vec<Recommendation>,
}

/// A user whose interests are like ours. The items of `GET /interests/similar-users`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SimilarUser {
  /// the user
  #[schema(example = "alice")]
  pub username: String,
  /// how alike, as the server rates it; higher is more alike
  pub rating: u32,
}

/// A new password for our Soulseek account, the body of `PUT /application/password`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PasswordChange {
  /// the new password
  pub password: String,
}
