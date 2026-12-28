//! Uploads, downloads and the user groups uploads are queued by.
//!
//! A slot count or speed limit that is not set has no limit. Speed limits are in KiB/s.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::time::Duration;

use api_types::users::BuiltinGroup;
use cascade::Cascade;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::answers::{Figure, GroupAnswers, LARGEST_FIGURE};
use super::{NOT_SHARED, word_or_count};
use crate::enums::{
  DestinationExists, FreeSlot, GroupColor, QueueStrategy, RequestStyle, RetryPartial,
};

/// Uploads, downloads and upload groups.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Transfers {
  /// Uploads to other users.
  pub upload: Upload,
  /// Downloads from other users.
  pub download: Download,
  /// User groups that determine the upload queue, slots and limits of each user.
  pub groups: Groups,
  /// Automatic behavior of the transfers page.
  pub ui: TransfersUi,
}

impl Transfers {
  /// The total upload speed limit in KiB/s, the alternative one when `alternative`. No limit
  /// when `None`.
  pub fn upload_speed_limit(&self, alternative: bool) -> Option<u32> {
    if alternative {
      self.upload.alt_speed_limit
    } else {
      self.upload.speed_limit
    }
  }

  /// The total download speed limit in KiB/s, the alternative one when `alternative`. No limit
  /// when `None`.
  pub fn download_speed_limit(&self, alternative: bool) -> Option<u32> {
    if alternative {
      self.download.alt_speed_limit
    } else {
      self.download.speed_limit
    }
  }
}

/// Uploads to other users.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Upload {
  /// Maximum number of uploads running at once, across all groups. Lowering it lets running uploads
  /// finish and starts no new one until fewer run.
  #[cascade(env = "RESEEK_UPLOAD_SLOTS", cli = "--upload-slots")]
  pub slots: u32,
  /// Total upload speed limit in KiB/s. No limit when not set.
  #[cascade(env = "RESEEK_UPLOAD_SPEED_LIMIT", cli = "--upload-speed-limit")]
  pub speed_limit: Option<u32>,
  /// Total upload speed limit in KiB/s while the alternative limits are on. No limit when not
  /// set.
  #[cascade(env = "RESEEK_UPLOAD_ALT_SPEED_LIMIT")]
  pub alt_speed_limit: Option<u32>,
  /// Per-user queue and download limits, unless the group of the user sets its own. Only the
  /// number of queued files is limited by default, so one user cannot queue every shared file.
  pub limits: Limits,
}

impl Default for Upload {
  fn default() -> Self {
    Self {
      slots: 10,
      speed_limit: None,
      alt_speed_limit: None,
      limits: Limits {
        queued: Limit {
          files: Some(1000),
          ..Limit::default()
        },
        ..Limits::default()
      },
    }
  }
}

/// Limits on what one user may queue and download, over three windows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Limits {
  /// Limits on what may be queued at once.
  pub queued: Limit,
  /// Limits on what may be downloaded in a day.
  pub daily: Limit,
  /// Limits on what may be downloaded in a week.
  pub weekly: Limit,
}

/// A limit on files, megabytes and failed transfers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Limit {
  /// Maximum number of files. `0` for no limit.
  pub files: Option<u32>,
  /// Maximum number of megabytes. `0` for no limit.
  pub megabytes: Option<u32>,
  /// Maximum number of failed transfers. `0` for no limit.
  pub failures: Option<u32>,
}

/// Downloads from other users.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Download {
  /// Number of downloads moving bytes at once. While that many move, no new file is asked for;
  /// below it, one waiting file is asked for per free slot, in queue order, and holds it until
  /// its user offers it or has it queued. A file waiting in a user's queue takes none, and its
  /// offer is always accepted, so more may move for a while. No limit when not set.
  #[cascade(env = "RESEEK_DOWNLOAD_SLOTS", cli = "--download-slots")]
  pub slots: Option<u32>,
  /// Total download speed limit in KiB/s. No limit when not set.
  #[cascade(env = "RESEEK_DOWNLOAD_SPEED_LIMIT", cli = "--download-speed-limit")]
  pub speed_limit: Option<u32>,
  /// Total download speed limit in KiB/s while the alternative limits are on. No limit when
  /// not set.
  #[cascade(env = "RESEEK_DOWNLOAD_ALT_SPEED_LIMIT")]
  pub alt_speed_limit: Option<u32>,
  /// How a file is requested: `queue`, as every current client does, or `transfer_request`, the
  /// older style.
  pub request_style: RequestStyle,
  /// Retries of failed downloads.
  pub retry: Retry,
  /// Destination of finished downloads.
  pub destination: Destination,
  /// Regular expressions matched against each file's remote path, ignoring case. Matching files are
  /// skipped in folder and selection downloads, never when downloaded on their own.
  #[cascade(env = "RESEEK_DOWNLOAD_FILTERS")]
  pub filters: Vec<String>,
  /// Files other users send this account without being asked.
  pub received: Received,
}

impl Default for Download {
  fn default() -> Self {
    Self {
      slots: None,
      speed_limit: None,
      alt_speed_limit: None,
      request_style: RequestStyle::default(),
      retry: Retry::default(),
      destination: Destination::default(),
      filters: vec![
        r"\.(exe|msi|scr|com|bat|lnk)$".to_string(),
        r"(^|[\\/])(thumbs\.db|desktop\.ini|\.ds_store)$".to_string(),
      ],
      received: Received::default(),
    }
  }
}

/// Files other users send this account without being asked. They are downloaded like any other
/// file, as a job started by their sender. Files matching the download filters are refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Received {
  /// Groups whose members may send this account files, such as `buddies`; `default` is everyone,
  /// and then a sender's name is not checked against their address. No one may when empty.
  pub from: Vec<String>,
  /// Largest file accepted. No limit when not set.
  #[cascade(kind = "size")]
  pub max_size: Option<bytesize::ByteSize>,
  /// Most files one user may be sending this account at once. When everyone may send, each
  /// address is held to it instead. `0` for no limit.
  pub max_files: u32,
}

impl Default for Received {
  fn default() -> Self {
    Self {
      from: Vec::new(),
      max_size: None,
      max_files: 100,
    }
  }
}

/// Retries of failed downloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Retry {
  /// Number of attempts per download, including the first. `1` disables retries.
  pub attempts: u32,
  /// Wait before the first retry. Each later wait doubles. Minimum: 1 second.
  #[serde(with = "crate::duration")]
  pub delay: Duration,
  /// Longest wait between retries. Minimum: 30 seconds.
  #[serde(with = "crate::duration")]
  pub max_delay: Duration,
  /// What a retry does with the part already downloaded: `resume` or `overwrite`.
  pub partial: RetryPartial,
}

impl Default for Retry {
  fn default() -> Self {
    Self {
      attempts: 6,
      delay: Duration::from_secs(5),
      max_delay: Duration::from_secs(60),
      partial: RetryPartial::default(),
    }
  }
}

/// Destination of finished downloads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Destination {
  /// Directory inside the downloads directory that finished files go to. `${SOURCE_USERNAME}`,
  /// `${SOURCE_PATH}`, `${SOURCE_DIRECTORY}`, `${JOB_ID}` (everything queued together),
  /// `${SEARCH_ID}` and `${SEARCH_TEXT}` are replaced with their values. `{}` puts files
  /// straight into the downloads directory. A download queued with a directory of its own goes
  /// there instead.
  pub subdirectory: Option<String>,
  /// What happens when the file already exists: `rename` or `overwrite`.
  pub exists: DestinationExists,
  /// Permissions of downloaded files and of the directories created for them.
  pub permissions: Permissions,
}

impl Default for Destination {
  fn default() -> Self {
    Self {
      subdirectory: Some("${SOURCE_DIRECTORY}".to_string()),
      exists: DestinationExists::default(),
      permissions: Permissions::default(),
    }
  }
}

/// Permissions of downloaded files.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Permissions {
  /// File mode in octal chmod form, such as `644`. The system default applies when not set.
  /// Has no effect on Windows.
  pub mode: Option<String>,
}

/// The group of users the server calls privileged.
pub const PRIVILEGED_GROUP: &str = BuiltinGroup::Privileged.as_str();
/// The group of users who share too little.
pub const LEECHERS_GROUP: &str = BuiltinGroup::Leechers.as_str();
/// The group of buddies.
pub const BUDDIES_GROUP: &str = BuiltinGroup::Buddies.as_str();
/// The group of everyone in no group with upload settings of its own.
pub const DEFAULT_GROUP: &str = BuiltinGroup::Default.as_str();
/// The group of users who are never served.
pub const BLACKLISTED_GROUP: &str = BuiltinGroup::Blacklisted.as_str();
/// The names a user-defined group cannot have.
pub const BUILTIN_GROUPS: [&str; 5] = [
  PRIVILEGED_GROUP,
  LEECHERS_GROUP,
  BUDDIES_GROUP,
  DEFAULT_GROUP,
  BLACKLISTED_GROUP,
];

/// Whether `name` can name a group: 1 to 32 of `a-z`, `0-9`, `_` and `-`.
pub fn is_group_name(name: &str) -> bool {
  let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
  !name.is_empty() && name.chars().count() <= 32 && name.chars().all(allowed)
}

/// User groups that determine the upload queue, slots and limits of each user. Each setting
/// comes from the highest group in the order the user is in that sets it, else from `default`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Groups {
  /// Order of the groups, highest first. Privileged users always go first and `default`, which
  /// is everyone, always last. Must list `buddies` and `leechers`; a user-defined group not
  /// listed goes just above `default`, and a name no group has is passed over.
  #[cascade(order)]
  pub order: Vec<String>,
  /// Everyone: the settings no higher group sets.
  pub default: Group,
  /// Users who share too little.
  pub leechers: Leechers,
  /// The buddies.
  pub buddies: Buddies,
  /// Users who are never served.
  pub blacklisted: Blacklisted,
  /// User-defined groups by name. A name is 1 to 32 characters from `a-z`, `0-9`, `_` and `-`.
  #[cascade(user_keyed)]
  pub user_defined: BTreeMap<String, UserDefinedGroup>,
}

impl Default for Groups {
  fn default() -> Self {
    Self {
      order: [BUDDIES_GROUP, LEECHERS_GROUP].map(str::to_string).into(),
      default: Group::default(),
      leechers: Leechers::default(),
      buddies: Buddies::default(),
      blacklisted: Blacklisted::default(),
      user_defined: BTreeMap::new(),
    }
  }
}

impl Groups {
  /// Every group but privileged and `default`, highest first: those of `order` that exist, then
  /// each user-defined group it leaves out, by name.
  pub fn ordered(&self) -> Vec<&str> {
    let mut ordered: Vec<&str> = self
      .order
      .iter()
      .map(String::as_str)
      .filter(|name| {
        [BUDDIES_GROUP, LEECHERS_GROUP].contains(name) || self.user_defined.contains_key(*name)
      })
      .collect();
    let left_out: Vec<&str> = self
      .user_defined
      .keys()
      .map(String::as_str)
      .filter(|name| !ordered.contains(name))
      .collect();
    ordered.extend(left_out);
    ordered
  }

  /// The upload settings of the group `name`; `None` for privileged and a name no group has.
  pub fn upload(&self, name: &str) -> Option<&GroupUpload> {
    match name {
      DEFAULT_GROUP => Some(&self.default.upload),
      LEECHERS_GROUP => Some(&self.leechers.upload),
      BUDDIES_GROUP => Some(&self.buddies.upload),
      name => Some(&self.user_defined.get(name)?.upload),
    }
  }

  /// Whether the users waiting in the queue of the group `name` get no uploads.
  pub fn has_no_slots(&self, name: &str) -> bool {
    self
      .upload(name)
      .is_some_and(|upload| upload.slots == Some(Slots::None))
  }

  /// What the members of the group `name` are told; `None` for privileged, `default` and
  /// blacklisted, whose answers no group's members fall through to, and a name no group has.
  pub fn answers(&self, name: &str) -> Option<&GroupAnswers> {
    match name {
      LEECHERS_GROUP => Some(&self.leechers.answers),
      BUDDIES_GROUP => Some(&self.buddies.answers),
      name => Some(&self.user_defined.get(name)?.answers),
    }
  }

  /// Whether users can be put in the group `name`: a user-defined one that lists no countries.
  pub fn takes_members(&self, name: &str) -> bool {
    self
      .user_defined
      .get(name)
      .is_some_and(|group| !group.is_by_country())
  }

  /// The user-defined groups whose members are the users of their countries, by name.
  pub fn by_country(&self) -> impl Iterator<Item = (&str, &UserDefinedGroup)> {
    self
      .user_defined
      .iter()
      .filter(|(_, group)| group.is_by_country())
      .map(|(name, group)| (name.as_str(), group))
  }
}

/// The buddies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Buddies {
  /// Upload queue and limits of buddies. Their slots and speed limit are always set and
  /// start at no limit, so buddies have a queue of their own served before everyone else and a
  /// buddy who shares too little is not slowed by the leechers' settings.
  pub upload: GroupUpload,
  /// What buddies are told about this account.
  pub answers: GroupAnswers,
}

impl Default for Buddies {
  fn default() -> Self {
    Self {
      upload: GroupUpload {
        slots: Some(Slots::Every),
        speed_limit: Some(0),
        ..GroupUpload::default()
      },
      answers: GroupAnswers::default(),
    }
  }
}

/// Uploads of a built-in group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Group {
  /// Upload queue and limits of the group.
  pub upload: GroupUpload,
}

/// Upload queue and limits of a group. A setting left unset is taken from the next group down
/// the order the user is in that sets it, and for `default` from the global settings.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct GroupUpload {
  /// How the group's own queue is served: `roundrobin`, one file per user in turn, or
  /// `firstinfirstout`, in the order queued. Setting it or `slots` gives the group a queue of
  /// its own.
  pub strategy: Option<QueueStrategy>,
  /// Maximum number of uploads of the group's own queue running at once, shared by its
  /// members. `0` for every slot. `none` for no uploads: the download requests of its members are
  /// refused with the group's refusal reason.
  pub slots: Option<Slots>,
  /// Total upload speed limit of the group's members together in KiB/s. `0` for no limit.
  pub speed_limit: Option<u32>,
  /// Per-user limits of the group.
  pub limits: Limits,
}

impl GroupUpload {
  /// Whether the group sets any upload setting.
  pub fn sets_any(&self) -> bool {
    *self != Self::default()
  }

  /// Whether the group has a queue of its own.
  pub fn own_queue(&self) -> bool {
    self.slots.is_some() || self.strategy.is_some()
  }
}

/// The upload slots of a group, written as `none` or a whole number, `0` for every slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slots {
  /// every slot
  Every,
  /// at most this many at once
  Count(NonZeroU32),
  /// no slot, so its members' requests are refused
  None,
}

/// How [`Slots::None`] is written.
const NO_SLOTS: &str = "none";

impl From<u32> for Slots {
  fn from(count: u32) -> Self {
    NonZeroU32::new(count).map_or(Self::Every, Self::Count)
  }
}

impl Serialize for Slots {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    match self {
      Self::Every => serializer.serialize_u32(0),
      Self::Count(count) => serializer.serialize_u32(count.get()),
      Self::None => serializer.serialize_str(NO_SLOTS),
    }
  }
}

impl<'de> Deserialize<'de> for Slots {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let count = word_or_count::deserialize(deserializer, NO_SLOTS)?;
    Ok(count.map_or(Self::None, Self::from))
  }
}

impl Cascade for Slots {
  fn shape() -> cascade::Shape {
    cascade::Shape::leaf(cascade::Kind::String)
  }
}

/// Users who share too little.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Leechers {
  /// Upload queue and limits of the group.
  pub upload: GroupUpload,
  /// What the group is told about this account.
  pub answers: GroupAnswers,
  /// Minimum a user must share to stay out of the group.
  pub thresholds: LeecherThresholds,
}

/// Minimum a user must share to not count as a leecher.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct LeecherThresholds {
  /// Minimum number of shared files.
  pub files: u32,
  /// Minimum number of shared directories.
  pub directories: u32,
}

impl Default for LeecherThresholds {
  fn default() -> Self {
    Self {
      files: 1,
      directories: 1,
    }
  }
}

/// Users who are never served.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Blacklisted {
  /// Usernames.
  pub members: Vec<String>,
  /// Regular expressions matched against usernames.
  pub patterns: Vec<String>,
  /// Networks whose users are refused. Their private messages are also dropped and their room
  /// messages hidden, once their address is known.
  pub cidrs: Vec<String>,
  /// What every user blocked from uploads is told about this account, wherever the block was
  /// made. They start at no slots, no free slot and the longest queue. A setting left unset is
  /// taken from the profile and the real figures, whatever groups the user is in, and a blocked
  /// user has no real place in the queue.
  pub answers: GroupAnswers,
}

impl Default for Blacklisted {
  fn default() -> Self {
    Self {
      members: Vec::new(),
      patterns: Vec::new(),
      cidrs: Vec::new(),
      answers: GroupAnswers {
        upload_slots: Some(Figure::Fixed(0)),
        queue_length: Some(Figure::Fixed(LARGEST_FIGURE)),
        free_slot: Some(FreeSlot::No),
        refusal_reason: Some(NOT_SHARED.to_string()),
        ..GroupAnswers::default()
      },
    }
  }
}

/// A user-defined group.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct UserDefinedGroup {
  /// Upload queue and limits of the group.
  pub upload: GroupUpload,
  /// What the group is told about this account.
  pub answers: GroupAnswers,
  /// Color the group is shown in.
  pub color: GroupColor,
  /// Two-letter codes of the countries whose users are the group's members, such as `SE`. The
  /// country is that of the user's address in `users.country_database`, and the group has no
  /// members while that is off. No one else can be put in such a group, and no share can be shown
  /// to it. Empty for a group users are put in.
  pub countries: Vec<String>,
}

impl UserDefinedGroup {
  /// Whether the group's members are the users of its countries.
  pub fn is_by_country(&self) -> bool {
    !self.countries.is_empty()
  }

  /// Whether `country`, a two-letter code, is one of the group's.
  pub fn has_country(&self, country: &str) -> bool {
    self
      .countries
      .iter()
      .any(|code| code.eq_ignore_ascii_case(country))
  }
}

/// Automatic behavior of the transfers page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct TransfersUi {
  /// How often the downloads page updates the queue position of the downloads on screen. Minimum:
  /// 30 seconds.
  #[cascade(env = "RESEEK_TRANSFERS_UI_QUEUE_REFRESH")]
  #[serde(with = "crate::duration")]
  pub queue_refresh: Duration,
}

impl Default for TransfersUi {
  fn default() -> Self {
    Self {
      queue_refresh: Duration::from_secs(120),
    }
  }
}

#[cfg(test)]
mod tests {
  use serde_json::json;

  use super::*;
  use crate::Options;

  #[test]
  fn a_groups_slots_are_every_one_a_count_or_none() {
    let options: Options = toml::from_str(
      "[transfers.groups.user_defined]\nevery = { upload = { slots = 0 } }\n\
       few = { upload = { slots = 3 } }\nblocked = { upload = { slots = \"None\" } }\n\
       unset = {}\n",
    )
    .unwrap();
    let groups = &options.transfers.groups;
    let written = |name: &str| serde_json::to_value(groups.upload(name).unwrap().slots).unwrap();
    assert_eq!(written("every"), json!(0));
    assert_eq!(written("few"), json!(3));
    assert_eq!(written("blocked"), json!("none"));
    assert_eq!(written("unset"), json!(null));
    assert_eq!(written(BUDDIES_GROUP), json!(0), "every slot by default");
    let refused: Vec<&str> = groups
      .ordered()
      .into_iter()
      .chain([DEFAULT_GROUP])
      .filter(|name| groups.has_no_slots(name))
      .collect();
    assert_eq!(refused, ["blocked"]);
    assert!(serde_json::from_value::<Slots>(json!("many")).is_err());
  }
}
