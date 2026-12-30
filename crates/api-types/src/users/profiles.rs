//! The known-users directory: what we store about every user we interacted with, the summary
//! and profile built from it, and the calls that list and change it.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{UserEndpoint, UserPresence};
use crate::events::UnblockReason;
use crate::messaging::conversations::ConversationSummary;
use crate::state::UserStatistics;
use crate::transfers::{
  SortOrder, TransferDirection, TransferSort, TransferState, TransferStateCategory,
};
use crate::users::blocking::{Block, BlockScope};

/// What puts a user in a group.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum GroupRule {
  /// we put them in it
  Manual,
  /// they are our buddy
  Buddies,
  /// the server calls them privileged
  Privileged,
  /// they share less than the group asks for
  SharesFewerThan,
  /// their address is in one of the group's countries
  Countries,
}

/// A group a user is in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserGroup {
  /// the group's name
  #[schema(example = "friends")]
  pub name: String,
  /// each rule that puts the user in it, at least one
  pub rules: Vec<GroupRule>,
  /// the configuration has the group; false for the name of a group it no longer has, which
  /// gives its members nothing
  pub defined: bool,
  /// the group sets at least one upload setting; one that sets none changes nothing about its
  /// members' uploads
  pub upload_settings: bool,
  /// the color the group is shown in, one of `blue`, `red`, `orange`, `amber`, `lime`, `green`,
  /// `teal`, `cyan`, `indigo`, `violet`, `pink` and `gray`; null for none
  #[schema(example = "violet")]
  pub color: Option<String>,
  /// what the group's members are blocked from, as a block with these scopes would
  pub blocked_from: Vec<BlockScope>,
}

/// What a user's uploads get from their groups. Each setting comes from the highest group in
/// the configured order they are in that sets it, else from `default`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserUploads {
  /// the group whose queue the user waits in: the highest of their groups with slots or a queue
  /// order of its own, else default
  #[schema(example = "buddies")]
  pub queue_group: String,
  /// the slots of that queue, null for every slot
  pub slots: Option<u32>,
  /// the group whose speed limit the user's uploads count against, which its members share: the
  /// highest of their groups that sets one, else default
  #[schema(example = "default")]
  pub speed_limit_group: String,
  /// that speed limit in KiB/s, null for none
  pub speed_limit: Option<u32>,
  /// each per-user limit one of the user's groups sets, with the group; the others are the
  /// global limits
  pub limits: Vec<GroupLimit>,
}

/// One per-user limit a group sets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupLimit {
  /// what is counted: queued at once, `daily` or `weekly`
  pub window: LimitWindow,
  /// what is limited
  pub measure: LimitMeasure,
  /// the limit, null for no limit
  pub limit: Option<u32>,
  /// the group that sets it
  #[schema(example = "leechers")]
  pub group: String,
}

/// What a per-user upload limit counts over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LimitWindow {
  /// what is queued at once
  Queued,
  /// the last day
  Daily,
  /// the last week
  Weekly,
}

/// What a per-user upload limit limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LimitMeasure {
  /// files
  Files,
  /// megabytes
  Megabytes,
  /// failed transfers
  Failures,
}

/// A group as the groups page lists it, the items of `GET /groups`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupSummary {
  /// the group's name
  #[schema(example = "friends")]
  pub name: String,
  /// the rules the group has, empty for one users are only put in and for `default`, which is
  /// everyone; users can be put in any group but that one
  pub rules: Vec<GroupRule>,
  /// the configuration has the group; false for the name of a group it no longer has, which
  /// gives its members nothing
  pub defined: bool,
  /// the group sets at least one upload setting; one that sets none changes nothing about its
  /// members' uploads
  pub upload_settings: bool,
  /// the color the group is shown in, one of `blue`, `red`, `orange`, `amber`, `lime`, `green`,
  /// `teal`, `cyan`, `indigo`, `violet`, `pink` and `gray`; null for none
  #[schema(example = "violet")]
  pub color: Option<String>,
  /// what the group's members are blocked from, as a block with these scopes would
  pub blocked_from: Vec<BlockScope>,
  /// how many users the directory knows in the group
  pub members: u64,
  /// the aliases of the shares only some groups see that are shown to this one; a member who is
  /// in it only by country sees none of them
  pub shares: Vec<String>,
}

/// Every group, the reply of `GET /groups`: highest first, `default` after them, then the names of
/// groups the configuration no longer has that still have members.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupList {
  /// the groups
  pub groups: Vec<GroupSummary>,
}

/// Where the members of a group go, the body of `POST /groups/{name}/members/move`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupMove {
  /// a group of the configuration other than `default`
  #[schema(example = "friends")]
  pub to: String,
}

/// How many users a call on a group's members changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GroupMembersChanged {
  /// the users moved or let go
  pub users: u64,
}

/// The statistics stored for a user, with when they were fetched.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoredStatistics {
  /// the statistics
  #[serde(flatten)]
  pub statistics: UserStatistics,
  /// when they were fetched
  pub fetched_at: DateTime<Utc>,
  /// the refresh asked for failed, so these are the values from before
  pub stale: bool,
}

/// The info stored for a user, without the description.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoredInfoSummary {
  /// the peer sent a picture
  pub has_picture: bool,
  /// where the stored picture is fetched, a URL that changes whenever the picture does; null
  /// when none is stored, as when pictures are not kept or this one is too large
  #[schema(
    example = "/api/v0/users/alice/picture?v=2cea274d0bedc39ec4ab6ba9e59ec889e3ed6fb56a1cf088a64d9b383378dc97"
  )]
  pub picture_url: Option<String>,
  /// the peer's upload slots; null when it sent -1, as some clients do for a count they don't
  /// know
  pub upload_slots: Option<u32>,
  /// how many uploads the peer had queued; null when it sent -1
  pub queue_length: Option<u32>,
  /// the peer had an upload slot free
  pub has_free_upload_slot: bool,
  /// when the info was fetched
  pub fetched_at: DateTime<Utc>,
  /// the refresh asked for failed, so these are the values from before
  pub stale: bool,
}

/// The info stored for a user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoredInfo {
  /// the peer's free text, may be empty
  pub description: String,
  /// the rest of the info
  #[serde(flatten)]
  pub info: StoredInfoSummary,
}

/// Counts of a user's transfers in one direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferCounts {
  /// completed successfully, removed ones included
  pub succeeded: u32,
  /// completed otherwise, removed ones included
  pub failed: u32,
  /// moving bytes or being set up
  pub active: u32,
  /// waiting in a queue
  pub queued: u32,
}

/// Counts of a user's transfers in one direction, with the bytes moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TransferFigures {
  /// the counts
  #[serde(flatten)]
  pub counts: TransferCounts,
  /// bytes moved by the succeeded transfers
  pub bytes: u64,
}

/// Counts of our private messages with a user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MessageCounts {
  /// from the user
  #[serde(rename = "in")]
  pub inbound: u32,
  /// to the user
  #[serde(rename = "out")]
  pub outbound: u32,
  /// from the user and not acknowledged
  pub unread: u32,
}

/// What we did with a user, computed when asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserFigures {
  /// our downloads from the user
  pub downloads: TransferFigures,
  /// our uploads to the user
  pub uploads: TransferFigures,
  /// when the latest transfer either way was asked for, null without one
  pub last_transfer_at: Option<DateTime<Utc>>,
  /// our private messages with the user
  pub messages: MessageCounts,
  /// when the latest private message either way was sent, null without one
  pub last_message_at: Option<DateTime<Utc>>,
}

/// What we did with a user, without the byte totals.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SummaryFigures {
  /// our downloads from the user
  pub downloads: TransferCounts,
  /// our uploads to the user
  pub uploads: TransferCounts,
  /// when the latest transfer either way was asked for, null without one
  pub last_transfer_at: Option<DateTime<Utc>>,
  /// our private messages with the user
  pub messages: MessageCounts,
  /// when the latest private message either way was sent, null without one
  pub last_message_at: Option<DateTime<Utc>>,
}

/// A user on our buddy list: listed first, their presence followed from one login to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Buddy {
  /// we are told when they come online, go away or go offline
  pub notify_presence: bool,
}

/// The body of `PUT /users/{username}/buddy`, which makes a user our buddy or changes how. A
/// field left out keeps its value, false for a new buddy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BuddyChange {
  /// we are told when they come online, go away or go offline
  pub notify_presence: Option<bool>,
}

/// What the known-users directory holds about a user, shared by the summary and the profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KnownUser {
  /// the user
  #[schema(example = "alice")]
  pub username: String,
  /// the directory has a row for the user; when false every stored field is null, zero or
  /// empty
  pub known: bool,
  /// when we first interacted with the user, null when not known
  pub first_seen_at: Option<DateTime<Utc>>,
  /// when we last interacted with the user, null when not known
  pub last_seen_at: Option<DateTime<Utc>>,
  /// the last presence observed, null when never observed
  pub presence: Option<UserPresence>,
  /// when `presence` was first observed after another one, null when never: the time it was
  /// last seen to change, which cannot reach back past a time we were not connected
  pub presence_at: Option<DateTime<Utc>>,
  /// the server last reported the user as privileged
  pub is_privileged: bool,
  /// the last statistics fetched, null when never
  pub statistics: Option<StoredStatistics>,
  /// the user's country as ISO 3166-1 alpha-2, from the server's room member lists, else from the
  /// country database when their address is known; null when neither says
  #[schema(example = "DE")]
  pub country_code: Option<String>,
  /// every group the user is in but the default group: those of the configuration, highest first,
  /// then those we put them in that it no longer has, by name
  pub groups: Vec<UserGroup>,
  /// what the user's uploads get, each setting from the highest group they are in that sets it
  pub uploads: UserUploads,
  /// our block of the user, or the configuration's; null when not blocked
  pub block: Option<Block>,
  /// chat notifications for the user are off
  pub muted: bool,
  /// the user is our buddy, with whether we are told of their presence; null for a user who is
  /// not
  pub buddy: Option<Buddy>,
  /// the user's address from the endpoint cache, null when not cached; never a round trip
  pub endpoint: Option<UserEndpoint>,
  /// our private conversation with the user, null when there is none
  pub conversation: Option<ConversationSummary>,
}

/// A user as the directory lists them, the data of a `users.updated` frame and the reply of
/// `GET /users/{username}/summary`. Built from stored data only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserSummary {
  /// what the directory holds
  #[serde(flatten)]
  pub user: KnownUser,
  /// the last info fetched without the description, null when never
  pub info: Option<StoredInfoSummary>,
  /// the first three lines of the description in the last info fetched, at most 300
  /// characters, null when never fetched
  pub description: Option<String>,
  /// the first two lines of our private notes about the user, null when there are none
  pub notes: Option<String>,
  /// what we did with the user
  pub figures: SummaryFigures,
  /// private messages from the user not acknowledged
  pub unread_messages: u32,
  /// transfers with the user that are queued or moving
  pub active_transfers: u32,
}

/// Everything known about a user, the reply of `GET /users/{username}/profile`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
  /// what the directory holds
  #[serde(flatten)]
  pub user: KnownUser,
  /// the last info fetched, null when never
  pub info: Option<StoredInfo>,
  /// our private notes about the user
  pub notes: String,
  /// what we did with the user
  pub figures: UserFigures,
}

/// What the user directory is sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum UserSort {
  /// the last interaction, latest first by default
  #[default]
  LastSeen,
  /// the username
  Username,
  /// the first interaction
  FirstSeen,
  /// the succeeded uploads
  Uploads,
  /// the succeeded downloads
  Downloads,
}

/// The query of `GET /users`, the known-users directory. Every filter given must match.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UserListQuery {
  /// a substring of the username, a group we put them in or the notes, matched ignoring case
  pub q: Option<String>,
  /// only blocked users, or only users not blocked
  pub blocked: Option<bool>,
  /// only users in this group, smart or one we put them in
  pub group: Option<String>,
  /// only our buddies, or only users who are not
  pub buddy: Option<bool>,
  /// only users last seen with this presence
  pub presence: Option<UserPresence>,
  /// only users with transfers, or only users without
  pub has_transfers: Option<bool>,
  /// what to sort by
  #[serde(default)]
  pub sort: UserSort,
  /// the order, the sort's own default when left out
  pub order: Option<SortOrder>,
  /// how many users to skip
  #[serde(default)]
  pub offset: u64,
  /// how many users the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /users/{username}/profile`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ProfileQuery {
  /// fetch the status, statistics and info from the network first, waiting 5 s at most
  #[serde(default)]
  pub refresh: bool,
}

/// Our private notes about a user, the body of `PUT /users/{username}/notes`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserNotes {
  /// the notes, at most 64 KiB
  pub notes: String,
}

/// The groups we put a user in, the body of `PUT /users/{username}/groups`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserGroups {
  /// groups of the configuration other than `default`, and any the user was put in already
  #[schema(example = json!(["friends", "jazz"]))]
  pub groups: Vec<String>,
}

/// The query of `GET /users/{username}/transfers`. Ties are broken by `requestedAt`, then by
/// the order the transfers were recorded in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UserTransfersQuery {
  /// only transfers in this direction, both when left out
  pub direction: Option<TransferDirection>,
  /// only transfers in this category, all when left out
  pub state: Option<TransferStateCategory>,
  /// what to sort by
  #[serde(default)]
  pub sort: TransferSort,
  /// the order: ascending for the username and the filename, descending for the others when
  /// left out
  pub order: Option<SortOrder>,
  /// how many transfers to skip
  #[serde(default)]
  pub offset: u64,
  /// how many transfers the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
}

/// The query of `GET /users/{username}/activity`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct UserActivityQuery {
  /// only what comes after the entry an earlier page ended on: that page's `next`; from the
  /// newest when left out
  pub cursor: Option<String>,
  /// how many entries to skip, counted from `cursor`
  #[serde(default)]
  pub offset: u64,
  /// how many entries the page holds at most
  #[serde(default = "crate::paging::default_limit")]
  #[param(minimum = 1, maximum = 500, default = crate::paging::default_limit)]
  pub limit: u32,
  /// the IANA time zone whose days the messages are counted by, UTC when left out
  #[param(example = "Europe/Berlin")]
  pub time_zone: Option<String>,
}

/// What a line of a user's activity is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UserActivityKind {
  /// a transfer with the user, at the time it ended, or was asked for while it has not
  #[serde(rename_all = "camelCase")]
  Transfer {
    /// the transfer's id
    id: Uuid,
    /// which way it goes
    direction: TransferDirection,
    /// the remote filename
    #[schema(example = "@@music\\Artist\\Album\\01 Track.flac")]
    filename: String,
    /// its state
    state: TransferState,
    /// why it failed, null when it did not
    error: Option<String>,
  },
  /// our private messages with the user on one day, at the time of the last of them
  #[serde(rename_all = "camelCase")]
  Messages {
    /// the day, in the time zone asked for
    day: NaiveDate,
    /// how many messages went either way on it
    count: u32,
  },
  /// the user was blocked
  #[serde(rename_all = "camelCase")]
  Blocked {
    /// the id of the event that says so
    id: Uuid,
    /// the subject of the principal that blocked them
    #[schema(example = "local:admin")]
    by: String,
    /// why, in the words of who blocked them, null when none was given
    reason: Option<String>,
  },
  /// the user's block was removed or expired
  #[serde(rename_all = "camelCase")]
  Unblocked {
    /// the id of the event that says so
    id: Uuid,
    /// why the block ended
    reason: UnblockReason,
    /// the subject of the principal that removed the block, null when it expired
    by: Option<String>,
  },
}

/// One line of what happened with a user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserActivity {
  /// when it happened
  pub at: DateTime<Utc>,
  /// what happened
  #[serde(flatten)]
  pub what: UserActivityKind,
}

/// A page of what happened with a user, the reply of `GET /users/{username}/activity`: transfers,
/// private messages by day, blocks and unblocks, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserActivityPage {
  /// the entries of the page
  pub items: Vec<UserActivity>,
  /// how many entries there are on every page together
  pub total: u64,
  /// what to give as `cursor` for the entries after this page, null when it holds the last
  pub next: Option<String>,
}

/// The query of `DELETE /users/{username}`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct DeleteUserQuery {
  /// also cancel the user's unfinished transfers and remove their transfers, close the
  /// conversation and delete its messages; a running transfer leaves the listings once it has
  /// ended
  #[serde(default)]
  pub purge: bool,
}

/// A user was deleted from the directory, the data of a `users.removed` frame.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserRemoved {
  /// the user
  pub username: String,
}
