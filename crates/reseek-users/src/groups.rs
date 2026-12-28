//! Which groups a user is in, what their uploads get from them, and what they are told of this
//! account. The smart groups take their members from what the server says: privileged by its
//! word, leechers by their statistics. A user-defined group that lists countries holds the users
//! whose address is in one. The manual ones are ours: buddies is the buddy list, and each other
//! user-defined group of the configuration holds the users we put in it. Default is everyone.
//!
//! Each setting comes from the highest group in the configured order the user is in that sets
//! it, else from default for uploads and from our profile and the real figures for what they are
//! told. The upload settings are the queue they wait in (a group setting slots or a queue order),
//! the speed limit they count against, and each per-user limit. Privileged users go before
//! everyone.

use std::collections::BTreeSet;
use std::net::IpAddr;

use api_types::users::{
  GroupKind, GroupLimit, LimitMeasure, LimitWindow, StatisticsSnapshot, UserGroup, UserPresence,
  UserUploads,
};

use super::store::Stored;
use reseek_config::enums::FreeSlot;
use reseek_config::{
  BLACKLISTED_GROUP, BUDDIES_GROUP, BUILTIN_GROUPS, DEFAULT_GROUP, Figure, GroupAnswers,
  GroupPicture, GroupUpload, LEECHERS_GROUP, Limits, Options, PRIVILEGED_GROUP, Slots,
};

/// What a user's groups are worked out from, besides the configuration, the buddy list and the
/// country database, and what else the server last said of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
  /// the server calls them privileged
  pub privileged: bool,
  /// their presence as the server last said, `None` until it said
  pub presence: Option<UserPresence>,
  /// their statistics as the server last said, with when; `None` until it said
  pub statistics: Option<StatisticsSnapshot>,
  /// the address the server last reported for them in this run, `None` until it was asked
  pub address: Option<IpAddr>,
  /// the groups we put them in, by name
  pub memberships: Vec<String>,
}

impl Facts {
  /// The facts a user's stored row holds.
  pub fn of(stored: &Stored) -> Self {
    Self {
      privileged: stored.is_privileged,
      presence: stored.presence.map(|(presence, _)| presence),
      statistics: stored
        .statistics
        .as_ref()
        .map(|(statistics, at)| StatisticsSnapshot {
          statistics: statistics.clone(),
          updated_at: *at,
        }),
      address: None,
      memberships: stored.groups.clone(),
    }
  }

  /// The server said something of the user in this run, so their groups are worked out from
  /// these facts rather than their row.
  pub fn heard(&self) -> bool {
    self.privileged || self.presence.is_some() || self.statistics.is_some()
  }
}

/// The groups a user is in, and what their uploads get from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
  /// every group they are in but default
  pub groups: Vec<UserGroup>,
  /// the server calls them privileged, so they go before everyone without per-user limits
  pub privileged: bool,
  /// the group whose queue they wait in
  pub queue: String,
  /// the group whose speed limit their uploads count against
  pub speed: String,
  /// the per-user limits their groups set, each field the highest group's that sets it; a field
  /// none sets is taken from the global limits
  pub limits: Limits,
  /// the user named is in a group for who they are and the request was not confirmed as theirs, so
  /// these are the groups of its address. False says nothing of who asks in the name of a user in
  /// no such group
  pub stranger: bool,
  /// the group that set each of `limits`' fields, in [`LIMIT_FIELDS`] order
  limit_groups: Vec<Option<String>>,
}

impl Placement {
  /// Whether a request must be confirmed to come from the user before these groups decide it:
  /// they are in a group for who they are, where a country's group is decided by the address
  /// alone.
  pub fn goes_by_name(&self) -> bool {
    self.groups.iter().any(|g| g.kind != GroupKind::Country)
  }

  /// The groups that decide which shares the user sees: their manual groups the configuration
  /// has.
  pub fn share_groups(&self) -> BTreeSet<String> {
    self
      .groups
      .iter()
      .filter(|g| g.kind == GroupKind::Manual && g.defined)
      .map(|g| g.name.clone())
      .collect()
  }

  /// The highest group they are in under `options`, privileged first and default last.
  pub fn highest<'a>(&self, options: &'a Options) -> &'a str {
    if self.privileged {
      return PRIVILEGED_GROUP;
    }
    let ordered = options.transfers.groups.ordered();
    ordered
      .into_iter()
      .find(|name| self.groups.iter().any(|g| g.name == *name))
      .unwrap_or(DEFAULT_GROUP)
  }

  /// Whether the user is in the group `name`; everyone is in default.
  pub fn is_in(&self, name: &str) -> bool {
    name == DEFAULT_GROUP || self.groups.iter().any(|g| g.name == name)
  }

  /// What their uploads get, as the API shows it, with the alternative speed limits in force
  /// when `alternative`. A privileged user's uploads go at the total upload limit in force, and
  /// they have no per-user limits.
  pub fn uploads(&self, options: &Options, alternative: bool) -> UserUploads {
    let groups = &options.transfers.groups;
    let global = options.transfers.upload.slots;
    let slots = match groups.upload(&self.queue).and_then(|upload| upload.slots) {
      Some(Slots::None) => Some(0),
      Some(Slots::Count(count)) => Some(count.get()).filter(|&count| count < global),
      Some(Slots::Every) | None => None,
    };
    let speed_limit = match self.speed.as_str() {
      PRIVILEGED_GROUP => options.transfers.upload_speed_limit(alternative),
      name => groups.upload(name).and_then(|upload| upload.speed_limit),
    }
    .filter(|&limit| limit != 0);
    let limits = LIMIT_FIELDS
      .iter()
      .filter(|_| !self.privileged)
      .zip(&self.limit_groups)
      .filter_map(|(field, group)| {
        Some(GroupLimit {
          window: field.window,
          measure: field.measure,
          limit: (field.get)(&self.limits).filter(|&limit| limit != 0),
          group: group.clone()?,
        })
      })
      .collect();
    UserUploads {
      queue: self.queue.clone(),
      slots: if self.privileged { None } else { slots },
      speed: self.speed.clone(),
      speed_limit,
      limits,
    }
  }
}

/// One field of the per-user limits: which window and measure it is, and how to read and set
/// it.
struct LimitField {
  window: LimitWindow,
  measure: LimitMeasure,
  get: fn(&Limits) -> Option<u32>,
  set: fn(&mut Limits, Option<u32>),
}

macro_rules! limit_field {
  ($window:ident, $measure:ident, $w:ident . $m:ident) => {
    LimitField {
      window: LimitWindow::$window,
      measure: LimitMeasure::$measure,
      get: |limits| limits.$w.$m,
      set: |limits, value| limits.$w.$m = value,
    }
  };
}

/// Every field of the per-user limits.
const LIMIT_FIELDS: [LimitField; 9] = [
  limit_field!(Queued, Files, queued.files),
  limit_field!(Queued, Megabytes, queued.megabytes),
  limit_field!(Queued, Failures, queued.failures),
  limit_field!(Daily, Files, daily.files),
  limit_field!(Daily, Megabytes, daily.megabytes),
  limit_field!(Daily, Failures, daily.failures),
  limit_field!(Weekly, Files, weekly.files),
  limit_field!(Weekly, Megabytes, weekly.megabytes),
  limit_field!(Weekly, Failures, weekly.failures),
];

/// Whether the server's word decides who is in the group `name`: the smart groups but default,
/// which holds everyone.
pub fn decided_by_server(name: &str) -> bool {
  name == PRIVILEGED_GROUP || name == LEECHERS_GROUP
}

/// The group `name` as the API shows it: a built-in group, a user-defined group of `options`,
/// or the name of one it does not have.
pub fn describe(options: &Options, name: &str) -> UserGroup {
  let groups = &options.transfers.groups;
  let (kind, defined, color) = match name {
    PRIVILEGED_GROUP => (GroupKind::Smart, true, Some("violet")),
    LEECHERS_GROUP => (GroupKind::Smart, true, Some("orange")),
    DEFAULT_GROUP => (GroupKind::Smart, true, None),
    BUDDIES_GROUP => (GroupKind::Manual, true, Some("green")),
    name => match groups.user_defined.get(name) {
      Some(group) if group.is_by_country() => {
        (GroupKind::Country, true, Some(group.color.as_str()))
      }
      Some(group) => (GroupKind::Manual, true, Some(group.color.as_str())),
      None => (GroupKind::Manual, false, None),
    },
  };
  UserGroup {
    name: name.to_string(),
    kind,
    defined,
    upload_settings: groups.upload(name).is_some_and(GroupUpload::sets_any),
    color: color.map(str::to_string),
  }
}

/// A group we put a user in. One named like a built-in group, which the API refuses but an
/// older tag may be, is a name the configuration does not have.
fn membership(options: &Options, name: &str) -> UserGroup {
  if BUILTIN_GROUPS.contains(&name) {
    return UserGroup {
      name: name.to_string(),
      kind: GroupKind::Manual,
      defined: false,
      upload_settings: false,
      color: None,
    };
  }
  describe(options, name)
}

/// Whether a user with `statistics` shares too little under `options`. Shares not known make
/// no leecher.
fn leeches(options: &Options, statistics: Option<&StatisticsSnapshot>) -> bool {
  let thresholds = &options.transfers.groups.leechers.thresholds;
  statistics.is_some_and(|snapshot| {
    let shared = &snapshot.statistics;
    shared.file_count < thresholds.files || shared.directory_count < thresholds.directories
  })
}

/// Whether a user's facts going from `before` to `after` move the groups they are shown in under
/// `options`: the first word on them in this run, from which their groups are worked out from
/// the facts rather than their row, or a change of privileges or of whether they share too
/// little.
pub fn moves(options: &Options, before: &Facts, after: &Facts) -> bool {
  (!before.heard() && after.heard())
    || before.privileged != after.privileged
    || leeches(options, before.statistics.as_ref()) != leeches(options, after.statistics.as_ref())
}

/// The groups of a user with `facts`, our buddy when `buddy` and at an address in `country`, under
/// `options`: privileged, leechers and buddies when they are in them, then the country's groups
/// and the groups we put them in, each by name. A user whose country is not known is in no
/// country's group.
pub fn place(options: &Options, facts: &Facts, buddy: bool, country: Option<&str>) -> Placement {
  let config = &options.transfers.groups;
  let mut groups = Vec::new();
  if facts.privileged {
    groups.push(describe(options, PRIVILEGED_GROUP));
  }
  if leeches(options, facts.statistics.as_ref()) {
    groups.push(describe(options, LEECHERS_GROUP));
  }
  if buddy {
    groups.push(describe(options, BUDDIES_GROUP));
  }
  if let Some(country) = country {
    groups.extend(
      config
        .by_country()
        .filter(|(_, group)| group.has_country(country))
        .map(|(name, _)| describe(options, name)),
    );
  }
  let mut memberships: Vec<&String> = facts.memberships.iter().collect();
  memberships.sort();
  memberships.dedup();
  groups.extend(
    memberships
      .into_iter()
      .map(|name| membership(options, name))
      // a user put in a group before it listed countries
      .filter(|group| group.kind != GroupKind::Country),
  );
  place_in(options, groups, facts.privileged)
}

/// What a user in `groups` gets from them under `options`, `privileged` when the server calls them
/// so.
pub fn place_in(options: &Options, groups: Vec<UserGroup>, privileged: bool) -> Placement {
  let config = &options.transfers.groups;
  let chain = chain(options, &groups, |name| config.upload(name));
  let (queue, speed) = if privileged {
    (PRIVILEGED_GROUP, PRIVILEGED_GROUP)
  } else {
    let queue = first_set(&chain, |upload| upload.own_queue().then_some(()));
    let speed = first_set(&chain, |upload| upload.speed_limit);
    (
      queue.map_or(DEFAULT_GROUP, |(name, ())| name),
      speed.map_or(DEFAULT_GROUP, |(name, _)| name),
    )
  };
  let (queue, speed) = (queue.to_string(), speed.to_string());
  let mut limits = Limits::default();
  let mut limit_groups = Vec::new();
  for field in &LIMIT_FIELDS {
    let set = first_set(&chain, |upload| (field.get)(&upload.limits));
    (field.set)(&mut limits, set.map(|(_, value)| value));
    limit_groups.push(set.map(|(name, _)| name.to_string()));
  }
  Placement {
    groups,
    privileged,
    queue,
    speed,
    limits,
    stranger: false,
    limit_groups,
  }
}

/// The `settings` of each of `groups` whose settings count, with its name, highest first, then
/// default's; a group `settings` has nothing for is left out.
fn chain<'a, S>(
  options: &'a Options,
  groups: &[UserGroup],
  settings: impl Fn(&'a str) -> Option<&'a S>,
) -> Vec<(&'a str, &'a S)> {
  options
    .transfers
    .groups
    .ordered()
    .into_iter()
    .filter(|name| groups.iter().any(|g| g.name == *name && g.defined))
    .chain([DEFAULT_GROUP])
    .filter_map(|name| Some((name, settings(name)?)))
    .collect()
}

/// The setting `get` reads from the first group of `chain` that sets it, with that group.
fn first_set<'a, S, T>(
  chain: &[(&'a str, &'a S)],
  get: impl Fn(&'a S) -> Option<T>,
) -> Option<(&'a str, T)> {
  chain
    .iter()
    .find_map(|(name, settings)| Some((*name, get(settings)?)))
}

/// Who asks, as far as what they are told goes.
#[derive(Clone, Copy, Debug)]
pub enum Asker<'a> {
  /// a user blocked from uploads, whatever groups they are in
  Blocked,
  /// a user in these groups, or a stranger in those of their address
  In(&'a Placement),
}

/// One setting of what a user is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<T> {
  /// what it is set to, which can be no text, no picture or the real figure
  pub value: T,
  /// the group that sets it, `blacklisted` for a blocked user
  pub group: String,
}

/// What a user is told of this account in place of what everyone is told. A setting that is
/// `None` comes from no group, so it is our profile's or the real figure.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers {
  /// profile text, its variables not yet replaced; empty for no text
  pub description: Option<Answer<String>>,
  /// profile picture
  pub picture: Option<Answer<GroupPicture>>,
  /// number of upload slots
  pub upload_slots: Option<Answer<Figure>>,
  /// number of queued uploads
  pub queue_length: Option<Answer<Figure>>,
  /// whether an upload slot is free
  pub free_slot: Option<Answer<FreeSlot>>,
  /// upload speed in search results in KiB/s
  pub upload_speed: Option<Answer<Figure>>,
  /// place in the upload queue of each file asked about
  pub queue_place: Option<Answer<Figure>>,
  /// reason a download is refused, its variables not yet replaced; empty for the built-in one
  pub refusal_reason: Option<Answer<String>>,
}

/// What `asker` is told under `options`: each setting from the highest group they are in that
/// sets it, and for a blocked user from the blocked users' answers alone.
pub fn answers(options: &Options, asker: Asker) -> Answers {
  let config = &options.transfers.groups;
  let chain = match asker {
    Asker::Blocked => vec![(BLACKLISTED_GROUP, &config.blacklisted.answers)],
    Asker::In(placement) => chain(options, &placement.groups, |name| config.answers(name)),
  };
  Answers {
    description: answer(&chain, |set| set.description.as_ref()),
    picture: answer(&chain, |set| set.picture.as_ref()),
    upload_slots: answer(&chain, |set| set.upload_slots.as_ref()),
    queue_length: answer(&chain, |set| set.queue_length.as_ref()),
    free_slot: answer(&chain, |set| set.free_slot.as_ref()),
    upload_speed: answer(&chain, |set| set.upload_speed.as_ref()),
    queue_place: answer(&chain, |set| set.queue_place.as_ref()),
    refusal_reason: answer(&chain, |set| set.refusal_reason.as_ref()),
  }
}

fn answer<T: Clone>(
  chain: &[(&str, &GroupAnswers)],
  get: fn(&GroupAnswers) -> Option<&T>,
) -> Option<Answer<T>> {
  first_set(chain, get).map(|(group, value)| Answer {
    value: value.clone(),
    group: group.to_string(),
  })
}

/// Each share alias of `shares.visible_to` with a group listed for it that no member can see
/// it through: one we put no users in, such as a misspelled name, a smart group or a country's
/// group.
pub fn unknown_share_groups(options: &Options) -> BTreeSet<(String, String)> {
  let groups = &options.transfers.groups;
  options
    .shares
    .visible_to
    .iter()
    .flat_map(|(alias, seen_by)| seen_by.iter().map(move |group| (alias, group)))
    .filter(|(_, group)| *group != BUDDIES_GROUP && !groups.takes_members(group))
    .map(|(alias, group)| (alias.clone(), group.clone()))
    .collect()
}

/// Each group of `transfers.download.received.from` no user can be in, such as a misspelled
/// name: one that is neither everyone, buddies, a smart group nor a user-defined group.
pub fn unknown_sender_groups(options: &Options) -> BTreeSet<String> {
  let known = [
    DEFAULT_GROUP,
    BUDDIES_GROUP,
    LEECHERS_GROUP,
    PRIVILEGED_GROUP,
  ];
  options
    .transfers
    .download
    .received
    .from
    .iter()
    .filter(|group| {
      !known.contains(&group.as_str())
        && !options.transfers.groups.user_defined.contains_key(*group)
    })
    .cloned()
    .collect()
}

/// Who our user info tells peers may send us files unasked, as the peer protocol counts it: 0 no
/// one, 1 everyone, 2 our buddies, 3 some users we permit, for groups of
/// `transfers.download.received.from` other than buddies. A group no one can be in counts as
/// none.
pub fn upload_permitted(options: &Options) -> u32 {
  let unknown = unknown_sender_groups(options);
  let groups: Vec<&str> = options
    .transfers
    .download
    .received
    .from
    .iter()
    .filter(|group| !unknown.contains(*group))
    .map(String::as_str)
    .collect();
  if groups.is_empty() {
    0
  } else if groups.contains(&DEFAULT_GROUP) {
    1
  } else if groups.iter().all(|group| *group == BUDDIES_GROUP) {
    2
  } else {
    3
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use api_types::state::UserStatistics;
  use chrono::Utc;
  use reseek_config::UserDefinedGroup;

  fn sharing(files: u32) -> Option<StatisticsSnapshot> {
    Some(StatisticsSnapshot {
      statistics: UserStatistics {
        average_speed: 0,
        directory_count: 4,
        file_count: files,
        upload_count: 0,
      },
      updated_at: Utc::now(),
    })
  }

  fn names(placement: &Placement) -> Vec<&str> {
    placement.groups.iter().map(|g| g.name.as_str()).collect()
  }

  fn order(options: &mut Options, names: &[&str]) {
    options.transfers.groups.order = names.iter().map(|n| n.to_string()).collect();
  }

  /// Options where the leechers get 1 slot, 32 KiB/s and 10 files a day, `throttled` sets 50
  /// KiB/s and 1 slot, and `jazz` sets nothing.
  fn options() -> Options {
    let mut options = Options::default();
    let groups = &mut options.transfers.groups;
    groups.leechers.upload = GroupUpload {
      slots: Some(Slots::from(1)),
      speed_limit: Some(32),
      ..GroupUpload::default()
    };
    groups.leechers.upload.limits.daily.files = Some(10);
    let throttled = GroupUpload {
      slots: Some(Slots::from(1)),
      speed_limit: Some(50),
      ..GroupUpload::default()
    };
    groups.user_defined.insert(
      "throttled".into(),
      UserDefinedGroup {
        upload: throttled,
        ..UserDefinedGroup::default()
      },
    );
    groups
      .user_defined
      .insert("jazz".into(), UserDefinedGroup::default());
    options
  }

  #[test]
  fn each_setting_comes_from_the_highest_group_that_sets_it() {
    let mut options = options();
    let mut facts = Facts {
      statistics: sharing(0),
      memberships: ["jazz", "gone"].map(String::from).to_vec(),
      ..Facts::default()
    };
    let leecher = place(&options, &facts, false, None);
    assert_eq!(names(&leecher), ["leechers", "gone", "jazz"]);
    assert_eq!(
      (leecher.queue.as_str(), leecher.speed.as_str()),
      ("leechers", "leechers"),
      "jazz sets nothing, so it changes nothing"
    );
    assert_eq!(leecher.limits.daily.files, Some(10));
    assert_eq!(
      leecher.share_groups(),
      ["jazz"].map(String::from).into(),
      "a group the configuration lacks gives nothing"
    );

    let buddy = place(&options, &facts, true, None);
    assert_eq!(
      (buddy.queue.as_str(), buddy.speed.as_str()),
      ("buddies", "buddies"),
      "the buddies' own slots and speed are above the leechers'"
    );
    let uploads = buddy.uploads(&options, false);
    assert_eq!(uploads.speed_limit, None, "the buddies' 0 is no limit");
    assert_eq!(uploads.slots, None, "and every slot");
    options.transfers.groups.buddies.upload.slots = Some(Slots::None);
    assert_eq!(buddy.uploads(&options, false).slots, Some(0));
    options.transfers.groups.buddies.upload.slots = Some(Slots::Every);
    assert_eq!(
      uploads.limits,
      [GroupLimit {
        window: LimitWindow::Daily,
        measure: LimitMeasure::Files,
        limit: Some(10),
        group: "leechers".into(),
      }],
      "the buddies set no daily files, so the leechers' still apply"
    );

    facts.memberships = vec!["throttled".into()];
    let below = place(&options, &facts, true, None);
    assert_eq!(
      below.speed, "buddies",
      "a group left out of the order goes just above default"
    );
    order(&mut options, &["throttled", "buddies", "leechers"]);
    let above = place(&options, &facts, true, None);
    assert_eq!(
      (above.queue.as_str(), above.speed.as_str()),
      ("throttled", "throttled")
    );
    assert_eq!(above.uploads(&options, false).speed_limit, Some(50));

    facts.privileged = true;
    let privileged = place(&options, &facts, true, None);
    assert_eq!(
      (privileged.queue.as_str(), privileged.speed.as_str()),
      ("privileged", "privileged")
    );
    assert!(
      privileged.uploads(&options, false).limits.is_empty(),
      "the leechers' daily limit does not apply to a privileged leecher"
    );
    options.transfers.upload.speed_limit = Some(500);
    options.transfers.upload.alt_speed_limit = Some(50);
    let speed = |alternative| privileged.uploads(&options, alternative).speed_limit;
    assert_eq!(
      (speed(false), speed(true)),
      (Some(500), Some(50)),
      "the total upload limit in force"
    );
  }

  #[test]
  fn a_share_listed_for_a_group_no_member_can_see_it_through_is_found() {
    let mut options = options();
    options.shares.visible_to = [
      (
        "Rare".to_string(),
        ["buddies", "jazz", "Jazz", "leechers"]
          .map(String::from)
          .to_vec(),
      ),
      ("Live".to_string(), Vec::new()),
    ]
    .into();
    let pair = |alias: &str, group: &str| (alias.to_string(), group.to_string());
    assert_eq!(
      unknown_share_groups(&options),
      [pair("Rare", "Jazz"), pair("Rare", "leechers")].into()
    );
  }

  #[test]
  fn a_group_no_one_can_be_in_is_found_among_those_who_may_send_files() {
    let mut options = options();
    options.transfers.download.received.from = [
      "default",
      "buddies",
      "leechers",
      "privileged",
      "jazz",
      "budies",
      "blacklisted",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
      unknown_sender_groups(&options),
      ["budies", "blacklisted"].map(String::from).into()
    );
  }

  #[test]
  fn everyone_holds_what_no_group_sets_and_built_in_names_are_never_ours() {
    let mut options = Options::default();
    options.transfers.groups.default.upload.speed_limit = Some(100);
    let facts = Facts {
      memberships: ["buddies", "privileged"].map(String::from).to_vec(),
      ..Facts::default()
    };
    let placed = place(&options, &facts, false, None);
    assert_eq!(
      (placed.queue.as_str(), placed.speed.as_str()),
      ("default", "default")
    );
    assert_eq!(placed.uploads(&options, false).speed_limit, Some(100));
    assert!(placed.uploads(&options, false).limits.is_empty());
    assert!(placed.groups.iter().all(|g| !g.defined));
    assert!(placed.share_groups().is_empty());
    assert!(placed.is_in("default"), "everyone is in default");
    let enough = Facts {
      statistics: sharing(10),
      ..Facts::default()
    };
    assert!(!place(&options, &enough, false, None).is_in("leechers"));
  }

  /// A user-defined group that holds the users of `countries` and tells them `answers`.
  fn group(countries: &[&str], answers: GroupAnswers) -> UserDefinedGroup {
    UserDefinedGroup {
      countries: countries.iter().map(ToString::to_string).collect(),
      answers,
      ..UserDefinedGroup::default()
    }
  }

  fn from_group<T>(value: T, group: &str) -> Option<Answer<T>> {
    Some(Answer {
      value,
      group: group.to_string(),
    })
  }

  #[test]
  fn a_countrys_group_holds_the_users_there_and_no_one_put_in_it() {
    let mut options = options();
    let mut nordic = group(&["SE", "no"], GroupAnswers::default());
    nordic.upload.speed_limit = Some(20);
    options
      .transfers
      .groups
      .user_defined
      .insert("nordic".into(), nordic);
    options.shares.visible_to = [("Rare".to_string(), vec!["nordic".to_string()])].into();
    let put_there = Facts {
      memberships: vec!["nordic".into(), "jazz".into()],
      ..Facts::default()
    };
    for country in ["SE", "NO"] {
      let placed = place(&options, &put_there, false, Some(country));
      assert_eq!(names(&placed), ["nordic", "jazz"], "once");
      assert_eq!(placed.groups[0].kind, GroupKind::Country);
      assert_eq!(placed.uploads(&options, false).speed_limit, Some(20));
      assert_eq!(placed.share_groups(), ["jazz".to_string()].into());
    }
    for country in [None, Some("DK")] {
      let placed = place(&options, &put_there, false, country);
      assert_eq!(names(&placed), ["jazz"], "{country:?}");
    }
    assert_eq!(
      unknown_share_groups(&options),
      [("Rare".to_string(), "nordic".to_string())].into()
    );
    let stranger = place(&options, &Facts::default(), false, Some("SE"));
    assert!(!stranger.goes_by_name());
    assert!(place(&options, &put_there, false, Some("SE")).goes_by_name());
  }

  #[test]
  fn each_answer_comes_from_the_highest_group_that_sets_it_none_and_real_included() {
    let mut options = options();
    let groups = &mut options.transfers.groups;
    groups.buddies.answers = GroupAnswers {
      description: Some(String::new()),
      upload_slots: Some(Figure::Real),
      ..GroupAnswers::default()
    };
    groups.leechers.answers = GroupAnswers {
      description: Some("share more".into()),
      picture: Some(GroupPicture::None),
      upload_slots: Some(Figure::Fixed(0)),
      queue_length: Some(Figure::Fixed(900)),
      ..GroupAnswers::default()
    };
    let everything = GroupAnswers {
      description: Some("hej".into()),
      picture: Some(GroupPicture::File("/hej.png".into())),
      upload_slots: Some(Figure::Fixed(1)),
      queue_length: Some(Figure::Real),
      free_slot: Some(FreeSlot::No),
      upload_speed: Some(Figure::Fixed(5)),
      queue_place: Some(Figure::Fixed(7)),
      refusal_reason: Some(String::new()),
    };
    groups
      .user_defined
      .insert("nordic".into(), group(&["SE"], everything));
    let facts = Facts {
      privileged: true,
      statistics: sharing(0),
      ..Facts::default()
    };
    let told = |options: &Options, facts: &Facts, buddy, country| {
      answers(options, Asker::In(&place(options, facts, buddy, country)))
    };
    assert_eq!(
      told(&options, &facts, true, Some("SE")),
      Answers {
        description: from_group(String::new(), "buddies"),
        picture: from_group(GroupPicture::None, "leechers"),
        upload_slots: from_group(Figure::Real, "buddies"),
        queue_length: from_group(Figure::Fixed(900), "leechers"),
        free_slot: from_group(FreeSlot::No, "nordic"),
        upload_speed: from_group(Figure::Fixed(5), "nordic"),
        queue_place: from_group(Figure::Fixed(7), "nordic"),
        refusal_reason: from_group(String::new(), "nordic"),
      },
      "a privileged user's other groups answer them"
    );

    order(&mut options, &["nordic", "leechers", "buddies"]);
    let reordered = told(&options, &facts, true, Some("SE"));
    assert_eq!(reordered.description, from_group("hej".into(), "nordic"));
    assert_eq!(reordered.queue_length, from_group(Figure::Real, "nordic"));

    // a request that is not its user's, from an address there and from one elsewhere
    let stranger = told(&options, &Facts::default(), false, Some("SE"));
    assert_eq!(stranger.description, from_group("hej".into(), "nordic"));
    assert_eq!(
      told(&options, &Facts::default(), false, None),
      Answers::default(),
      "our profile and the real figures"
    );
  }

  #[test]
  fn a_blocked_user_is_told_the_blocked_users_answers_and_no_groups() {
    let mut options = options();
    options.transfers.groups.buddies.answers.description = Some("hi".into());
    options.transfers.groups.blacklisted.answers.queue_length = None;
    options.transfers.groups.blacklisted.answers.picture = Some(GroupPicture::None);
    assert_eq!(
      answers(&options, Asker::Blocked),
      Answers {
        picture: from_group(GroupPicture::None, "blacklisted"),
        upload_slots: from_group(Figure::Fixed(0), "blacklisted"),
        free_slot: from_group(FreeSlot::No, "blacklisted"),
        refusal_reason: from_group(reseek_config::NOT_SHARED.into(), "blacklisted"),
        ..Answers::default()
      }
    );
  }
}
