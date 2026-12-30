//! Uploads, downloads and the user groups uploads are queued by.
//!
//! A slot count or speed limit that is not set has no limit. Speed limits are in KiB/s.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::time::Duration;

use api_types::users::GroupRule;
use api_types::users::blocking::BlockScope;
use cascade::Cascade;
use serde::{Deserialize, Serialize};

use super::answers::GroupAnswers;
use crate::enums::{DestinationExists, GroupColor, QueueStrategy, RequestStyle, RetryPartial};

/// Uploads, downloads and upload groups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Transfers {
  /// Uploads to other users.
  pub upload: Upload,
  /// Downloads from other users.
  pub download: Download,
  /// User groups by name, which determine the upload queue, slots and limits of each user. A user
  /// is in a group when any of its rules holds for them or they were put in it. `default` is
  /// everyone: it takes only upload settings and cannot be removed. A name is 1 to 32 characters
  /// from `a-z`, `0-9`, `_` and `-`.
  #[cascade(user_keyed)]
  pub groups: BTreeMap<String, Group>,
  /// Order of the groups, highest first. Each setting comes from the highest group the user is in
  /// that sets it. A group not listed goes just above `default`, which is always last, and a name
  /// no group has is passed over.
  #[cascade(order)]
  pub group_order: Vec<String>,
  /// Automatic behavior of the transfers page.
  pub ui: TransfersUi,
}

impl Default for Transfers {
  fn default() -> Self {
    let no_limit = Limit {
      files: Some(0),
      megabytes: Some(0),
      failures: Some(0),
    };
    let privileged = Group {
      privileged: true,
      upload: GroupUpload {
        strategy: Some(QueueStrategy::FirstInFirstOut),
        slots: Some(Slots::Every),
        speed_limit: Some(0),
        limits: Limits {
          queued: no_limit.clone(),
          daily: no_limit.clone(),
          weekly: no_limit,
        },
      },
      color: GroupColor::Violet,
      ..Group::default()
    };
    // slots of their own, so buddies have a queue served before everyone else's, and no speed
    // limit, so one who shares too little is not slowed by the leechers' settings
    let buddies = Group {
      buddies: true,
      upload: GroupUpload {
        slots: Some(Slots::Every),
        speed_limit: Some(0),
        ..GroupUpload::default()
      },
      color: GroupColor::Green,
      ..Group::default()
    };
    let leechers = Group {
      shares_fewer_than: SharesFewerThan {
        files: Some(1),
        directories: Some(1),
      },
      color: GroupColor::Orange,
      ..Group::default()
    };
    let shipped = [
      ("privileged", privileged),
      ("buddies", buddies),
      ("leechers", leechers),
    ];
    Self {
      upload: Upload::default(),
      download: Download::default(),
      group_order: shipped.iter().map(|(name, _)| name.to_string()).collect(),
      groups: shipped
        .into_iter()
        .chain([(DEFAULT_GROUP, Group::default())])
        .map(|(name, group)| (name.to_string(), group))
        .collect(),
      ui: TransfersUi::default(),
    }
  }
}

impl Transfers {
  /// Every group but `default` with its name, highest first: those of `group_order` that exist,
  /// then each it leaves out, by name.
  pub fn ordered_groups(&self) -> Vec<(&str, &Group)> {
    let listed = self
      .group_order
      .iter()
      .filter_map(|name| self.groups.get_key_value(name));
    let left_out = self
      .groups
      .iter()
      .filter(|(name, _)| !self.group_order.contains(name));
    listed
      .chain(left_out)
      .filter(|(name, _)| *name != DEFAULT_GROUP)
      .map(|(name, group)| (name.as_str(), group))
      .collect()
  }

  /// The upload settings of everyone.
  ///
  /// # Panics
  ///
  /// When the configuration has no group `default`, which the checks refuse.
  pub fn everyones_upload(&self) -> &GroupUpload {
    let everyone = self.groups.get(DEFAULT_GROUP);
    &everyone
      .expect("the checks refuse a configuration without it")
      .upload
  }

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
  /// Groups whose members may send this account files; `default` is everyone, and then a sender's
  /// name is not checked against their address. No one may when empty.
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

/// The group of everyone, which holds the settings no group of the user sets.
pub const DEFAULT_GROUP: &str = "default";

/// Whether `name` can name a group: 1 to 32 of `a-z`, `0-9`, `_` and `-`.
pub fn is_group_name(name: &str) -> bool {
  let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-';
  !name.is_empty() && name.chars().count() <= 32 && name.chars().all(allowed)
}

/// A user group. A user is in it when any of its rules holds for them, or when they were put in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Group {
  /// Puts the buddies in the group.
  pub buddies: bool,
  /// Puts the users the server calls privileged in the group.
  pub privileged: bool,
  /// Puts users who share less than this in the group.
  pub shares_fewer_than: SharesFewerThan,
  /// Puts the users of these countries in the group: two-letter codes such as `SE`. The country is
  /// that of the user's address in `users.country_database`, and holds for no one while that is
  /// off. A share shown to the group is not shown to a user who is in it only by country.
  pub countries: Vec<String>,
  /// Upload queue and limits of the group.
  pub upload: GroupUpload,
  /// What the group is told about this account.
  pub answers: GroupAnswers,
  /// What the group's members are blocked from, as a block with these scopes would: any of
  /// `uploads`, `searches`, `browse`, `messages`, `rooms`, `downloads` and `distributed`. A
  /// member blocked from uploads is told no free slot and the longest queue unless the group's
  /// answers say otherwise. A member by country is blocked only while their address is known. A
  /// member by privileges or shares is blocked from messages, rooms, downloads and the distributed
  /// network only once the server has told of them.
  pub blocked_from: Vec<String>,
  /// Color the group is shown in.
  pub color: GroupColor,
}

impl Group {
  /// The rules the group has, none for one users are only put in.
  pub fn rules(&self) -> Vec<GroupRule> {
    [
      (self.buddies, GroupRule::Buddies),
      (self.privileged, GroupRule::Privileged),
      (self.shares_fewer_than.is_set(), GroupRule::SharesFewerThan),
      (!self.countries.is_empty(), GroupRule::Countries),
    ]
    .into_iter()
    .filter_map(|(set, rule)| set.then_some(rule))
    .collect()
  }

  /// Whether the group's members are blocked from `scope`.
  pub fn blocks(&self, scope: BlockScope) -> bool {
    // the configuration is only loaded once every name in it is a scope
    self
      .blocked_from
      .iter()
      .any(|name| name.parse() == Ok(scope))
  }

  /// Whether `country`, a two-letter code, is one of the group's.
  pub fn has_country(&self, country: &str) -> bool {
    self
      .countries
      .iter()
      .any(|code| code.eq_ignore_ascii_case(country))
  }
}

/// The least a user must share to stay out of a group. One who shares fewer files or fewer
/// directories is in it, once the server has given their statistics.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct SharesFewerThan {
  /// Number of shared files. The files count for nothing when not set.
  pub files: Option<u32>,
  /// Number of shared directories. The directories count for nothing when not set.
  pub directories: Option<u32>,
}

impl SharesFewerThan {
  /// Whether the group has the rule.
  pub fn is_set(&self) -> bool {
    self.files.is_some() || self.directories.is_some()
  }

  /// Whether a user sharing `files` files in `directories` directories shares less.
  pub fn holds(&self, files: u32, directories: u32) -> bool {
    self.files.is_some_and(|least| files < least)
      || self.directories.is_some_and(|least| directories < least)
  }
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
  /// members. `0` for every slot.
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

/// The upload slots of a group, written as a whole number, `0` for every slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u32", into = "u32")]
pub enum Slots {
  /// every slot
  Every,
  /// at most this many at once
  Count(NonZeroU32),
}

impl From<u32> for Slots {
  fn from(count: u32) -> Self {
    NonZeroU32::new(count).map_or(Self::Every, Self::Count)
  }
}

impl From<Slots> for u32 {
  fn from(slots: Slots) -> Self {
    match slots {
      Slots::Every => 0,
      Slots::Count(count) => count.get(),
    }
  }
}

impl Cascade for Slots {
  fn shape() -> cascade::Shape {
    cascade::Shape::leaf(cascade::Kind::Integer)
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
  use crate::testing::temp_config;

  #[test]
  fn a_groups_slots_are_every_one_or_a_count() {
    let options = temp_config(
      "[transfers.groups]\nevery = { upload = { slots = 0 } }\n\
       few = { upload = { slots = 3 } }\nunset = {}\n",
    )
    .config
    .current();
    let groups = &options.values.transfers.groups;
    let written = |name: &str| serde_json::to_value(groups[name].upload.slots).unwrap();
    assert_eq!(written("every"), json!(0));
    assert_eq!(written("few"), json!(3));
    assert_eq!(written("unset"), json!(null));
    assert_eq!(written("buddies"), json!(0), "every slot by default");
    assert!(serde_json::from_value::<Slots>(json!("none")).is_err());
  }

  #[test]
  fn the_order_goes_before_the_groups_it_leaves_out_and_everyone_last() {
    let names = |config: &str| {
      let options = temp_config(config).config.current();
      let ordered = options.values.transfers.ordered_groups();
      ordered
        .iter()
        .map(|(name, _)| name.to_string())
        .collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["privileged", "buddies", "leechers"]);
    assert_eq!(
      names(
        "[transfers]\ngroup_order = [\"gone\", \"leechers\", \"privileged\"]\n\
         [transfers.groups]\nfriends = {}\nprivileged = false\n",
      ),
      ["leechers", "buddies", "friends"]
    );
  }

  #[test]
  fn sharing_fewer_of_either_is_sharing_less() {
    let rule = |files, directories| SharesFewerThan { files, directories };
    assert!(!rule(None, None).holds(0, 0));
    assert!(rule(Some(1), None).holds(0, 9) && !rule(Some(1), None).holds(1, 0));
    assert!(rule(Some(1), Some(1)).holds(1, 0) && rule(Some(1), Some(1)).holds(0, 1));
    assert!(!rule(Some(1), Some(1)).holds(1, 1));
  }
}
