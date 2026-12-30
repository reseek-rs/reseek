//! Which groups a user is in, what their uploads get from them, and what they are told of this
//! account. A user is in a group when any rule of it holds for them: they are a buddy, the server
//! calls them privileged, their statistics are below its bounds, or their address is in one of its
//! countries. They are also in every group we put them in. Default is everyone.
//!
//! Each setting comes from the highest group in the configured order the user is in that sets
//! it, else from default for uploads and from our profile and the real figures for what they are
//! told. The upload settings are the queue they wait in (a group setting slots or a queue order),
//! the speed limit they count against, and each per-user limit.

use std::collections::BTreeSet;
use std::net::IpAddr;

use api_types::users::blocking::BlockScope;
use api_types::users::{
  GroupLimit, GroupRule, LimitMeasure, LimitWindow, StatisticsSnapshot, UserGroup, UserPresence,
  UserUploads,
};

use super::store::Stored;
use reseek_config::enums::FreeSlot;
use reseek_config::{
  DEFAULT_GROUP, Figure, Group, GroupAnswers, GroupPicture, LARGEST_FIGURE, Limits, Options, Slots,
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

/// Whether the user is in `group` for who they are, by any rule but its countries.
fn by_name(group: &UserGroup) -> bool {
  group.rules.iter().any(|rule| *rule != GroupRule::Countries)
}

/// The groups a user is in, and what their uploads get from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
  /// every group they are in but default, highest first, then the ones we put them in that the
  /// configuration does not have, by name
  pub groups: Vec<UserGroup>,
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
  /// they are in a group for who they are, where a country's rule is decided by the address
  /// alone.
  pub fn goes_by_name(&self) -> bool {
    self.groups.iter().any(by_name)
  }

  /// The groups that decide which shares the user sees: those the configuration has that they are
  /// in for more than their country.
  pub fn share_groups(&self) -> BTreeSet<String> {
    self
      .groups
      .iter()
      .filter(|g| g.defined && by_name(g))
      .map(|g| g.name.clone())
      .collect()
  }

  /// The highest group they are in that the configuration has, default when they are in none.
  pub fn highest(&self) -> &str {
    self
      .groups
      .iter()
      .find(|g| g.defined)
      .map_or(DEFAULT_GROUP, |g| g.name.as_str())
  }

  /// Whether the user is in the group `name`; everyone is in default.
  pub fn is_in(&self, name: &str) -> bool {
    name == DEFAULT_GROUP || self.groups.iter().any(|g| g.name == name)
  }

  /// What their uploads get, as the API shows it.
  pub fn uploads(&self, options: &Options) -> UserUploads {
    let transfers = &options.transfers;
    let slots = match transfers.groups[&self.queue].upload.slots {
      Some(Slots::Count(count)) => {
        Some(count.get()).filter(|&count| count < transfers.upload.slots)
      }
      Some(Slots::Every) | None => None,
    };
    let speed_limit = transfers.groups[&self.speed].upload.speed_limit;
    let limits = LIMIT_FIELDS
      .iter()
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
      queue_group: self.queue.clone(),
      slots,
      speed_limit_group: self.speed.clone(),
      speed_limit: speed_limit.filter(|&limit| limit != 0),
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

/// Whether the server's word can put a user in `group`: their privileges or their statistics.
pub fn decided_by_server(group: &Group) -> bool {
  group.privileged || group.shares_fewer_than.is_set()
}

/// The group `name`, whose configuration is `group` when it has one, as the API shows it, with a
/// user in it by `rules`. Default has no color of its own.
pub fn shown(name: &str, group: Option<&Group>, rules: Vec<GroupRule>) -> UserGroup {
  UserGroup {
    name: name.to_string(),
    rules,
    defined: group.is_some(),
    upload_settings: group.is_some_and(|group| group.upload.sets_any()),
    color: group
      .filter(|_| name != DEFAULT_GROUP)
      .map(|group| group.color.as_str().to_string()),
    blocked_from: group.map(blocked_from).unwrap_or_default(),
  }
}

/// The scopes `group` blocks its members from.
fn blocked_from(group: &Group) -> Vec<BlockScope> {
  BlockScope::ALL
    .into_iter()
    .filter(|scope| group.blocks(*scope))
    .collect()
}

/// Whether a user with `statistics` shares less than `group` asks. Shares not known are not
/// less.
fn shares_too_little(group: &Group, statistics: Option<&StatisticsSnapshot>) -> bool {
  statistics.is_some_and(|snapshot| {
    let shared = &snapshot.statistics;
    group
      .shares_fewer_than
      .holds(shared.file_count, shared.directory_count)
  })
}

/// Whether a user's facts going from `before` to `after` move the groups they are shown in under
/// `options`: the first word on them in this run, from which their groups are worked out from
/// the facts rather than their row, or a change of privileges or of which groups they share too
/// little for.
pub fn moves(options: &Options, before: &Facts, after: &Facts) -> bool {
  (!before.heard() && after.heard())
    || before.privileged != after.privileged
    || options.transfers.groups.values().any(|group| {
      shares_too_little(group, before.statistics.as_ref())
        != shares_too_little(group, after.statistics.as_ref())
    })
}

/// The groups of a user with `facts`, our buddy when `buddy` and at an address in `country`, under
/// `options`, each with every rule that puts them in it. A user whose country is not known is in no
/// group by country.
pub fn place(options: &Options, facts: &Facts, buddy: bool, country: Option<&str>) -> Placement {
  let transfers = &options.transfers;
  let mut groups: Vec<UserGroup> = transfers
    .ordered_groups()
    .into_iter()
    .filter_map(|(name, group)| {
      let rules: Vec<GroupRule> = rules_held(name, group, facts, buddy, country)
        .into_iter()
        .filter_map(|(holds, rule)| holds.then_some(rule))
        .collect();
      (!rules.is_empty()).then(|| shown(name, Some(group), rules))
    })
    .collect();
  let gone: BTreeSet<&String> = facts
    .memberships
    .iter()
    .filter(|name| !transfers.groups.contains_key(*name))
    .collect();
  groups.extend(
    gone
      .into_iter()
      .map(|name| shown(name, None, vec![GroupRule::Manual])),
  );
  place_in(options, groups)
}

/// Each way into `group`, named `name`, with whether it holds for a user with `facts`, our buddy
/// when `buddy` and at an address in `country`.
fn rules_held(
  name: &str,
  group: &Group,
  facts: &Facts,
  buddy: bool,
  country: Option<&str>,
) -> [(bool, GroupRule); 5] {
  [
    (
      facts.memberships.iter().any(|member_of| member_of == name),
      GroupRule::Manual,
    ),
    (group.buddies && buddy, GroupRule::Buddies),
    (group.privileged && facts.privileged, GroupRule::Privileged),
    (
      shares_too_little(group, facts.statistics.as_ref()),
      GroupRule::SharesFewerThan,
    ),
    (
      country.is_some_and(|country| group.has_country(country)),
      GroupRule::Countries,
    ),
  ]
}

/// Whether a group of `options` that blocks from `scope` has a user with `facts`, our buddy when
/// `buddy`, as a member. `country` gives the country of their address and is asked only while
/// such a group goes by country: a user whose country is not known is in no group by it.
pub fn group_blocks(
  options: &Options,
  scope: BlockScope,
  facts: &Facts,
  buddy: bool,
  country: impl FnOnce() -> Option<String>,
) -> bool {
  let blocking: Vec<(&String, &Group)> = options
    .transfers
    .groups
    .iter()
    .filter(|(name, group)| *name != DEFAULT_GROUP && group.blocks(scope))
    .collect();
  if blocking.is_empty() {
    return false;
  }
  let country = if blocking
    .iter()
    .any(|(_, group)| !group.countries.is_empty())
  {
    country()
  } else {
    None
  };
  blocking.into_iter().any(|(name, group)| {
    rules_held(name, group, facts, buddy, country.as_deref())
      .iter()
      .any(|(holds, _)| *holds)
  })
}

/// What a user in `groups`, highest first, gets from them under `options`.
pub fn place_in(options: &Options, groups: Vec<UserGroup>) -> Placement {
  let chain = chain(options, &groups, |group| &group.upload);
  let queue = first_set(&chain, |upload| upload.own_queue().then_some(()));
  let queue = queue.map_or(DEFAULT_GROUP, |(name, ())| name).to_string();
  let speed = first_set(&chain, |upload| upload.speed_limit);
  let speed = speed.map_or(DEFAULT_GROUP, |(name, _)| name).to_string();
  let mut limits = Limits::default();
  let mut limit_groups = Vec::new();
  for field in &LIMIT_FIELDS {
    let set = first_set(&chain, |upload| (field.get)(&upload.limits));
    (field.set)(&mut limits, set.map(|(_, value)| value));
    limit_groups.push(set.map(|(name, _)| name.to_string()));
  }
  Placement {
    groups,
    queue,
    speed,
    limits,
    stranger: false,
    limit_groups,
  }
}

/// The `settings` of each of `groups` the configuration has, with its name, in the order given,
/// then default's.
fn chain<'a, S>(
  options: &'a Options,
  groups: &[UserGroup],
  settings: impl Fn(&'a Group) -> &'a S,
) -> Vec<(&'a str, &'a S)> {
  groups
    .iter()
    .map(|group| group.name.as_str())
    .chain([DEFAULT_GROUP])
    .filter_map(|name| options.transfers.groups.get_key_value(name))
    .map(|(name, group)| (name.as_str(), settings(group)))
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

/// One setting of what a user is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<T> {
  /// what it is set to, which can be no text, no picture or the real figure
  pub value: T,
  /// the group that sets it, `None` for what a blocked user is told when no group of theirs does
  pub group: Option<String>,
}

/// What a user is told of this account in place of what everyone is told. A setting that is
/// `None` is not set, so it is our profile's or the real figure.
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

/// What a user in the groups of `placement`, or a stranger in those of their address, is told under
/// `options`: each setting from the highest group they are in that sets it.
pub fn answers(options: &Options, placement: &Placement) -> Answers {
  told_by(&chain(options, &placement.groups, |group| &group.answers))
}

/// Each setting from the first group of `chain` that sets it.
fn told_by(chain: &[(&str, &GroupAnswers)]) -> Answers {
  Answers {
    description: answer(chain, |set| set.description.as_ref()),
    picture: answer(chain, |set| set.picture.as_ref()),
    upload_slots: answer(chain, |set| set.upload_slots.as_ref()),
    queue_length: answer(chain, |set| set.queue_length.as_ref()),
    free_slot: answer(chain, |set| set.free_slot.as_ref()),
    upload_speed: answer(chain, |set| set.upload_speed.as_ref()),
    queue_place: answer(chain, |set| set.queue_place.as_ref()),
    refusal_reason: answer(chain, |set| set.refusal_reason.as_ref()),
  }
}

/// What a user blocked from uploads, in the groups of `placement`, is told under `options`: each
/// setting from the highest of their groups that blocks from uploads and sets it. Otherwise no
/// upload slots, no free slot, the longest queue and the reason set for blocks, and the rest is
/// what everyone is told. Their other groups count for nothing.
pub fn blocked_answers(options: &Options, placement: &Placement) -> Answers {
  fn told<T>(value: T) -> Option<Answer<T>> {
    Some(Answer { value, group: None })
  }
  let chain: Vec<(&str, &GroupAnswers)> = chain(options, &placement.groups, |group| group)
    .into_iter()
    .filter(|(_, group)| group.blocks(BlockScope::Uploads))
    .map(|(name, group)| (name, &group.answers))
    .collect();
  let set = told_by(&chain);
  Answers {
    upload_slots: set.upload_slots.or_else(|| told(Figure::Fixed(0))),
    free_slot: set.free_slot.or_else(|| told(FreeSlot::No)),
    queue_length: set
      .queue_length
      .or_else(|| told(Figure::Fixed(LARGEST_FIGURE))),
    refusal_reason: set
      .refusal_reason
      .or_else(|| told(options.blocking.refusal_reason.clone())),
    ..set
  }
}

fn answer<T: Clone>(
  chain: &[(&str, &GroupAnswers)],
  get: fn(&GroupAnswers) -> Option<&T>,
) -> Option<Answer<T>> {
  first_set(chain, get).map(|(group, value)| Answer {
    value: value.clone(),
    group: Some(group.to_string()),
  })
}

/// Each share alias of `shares.visible_to` with a group listed for it that the configuration does
/// not have, such as a misspelled name, or that is default: a share is shown to no one through
/// either.
pub fn unknown_share_groups(options: &Options) -> BTreeSet<(String, String)> {
  options
    .shares
    .visible_to
    .iter()
    .flat_map(|(alias, seen_by)| seen_by.iter().map(move |group| (alias, group)))
    .filter(|(_, group)| *group == DEFAULT_GROUP || !options.transfers.groups.contains_key(*group))
    .map(|(alias, group)| (alias.clone(), group.clone()))
    .collect()
}

/// Each group of `transfers.download.received.from` the configuration does not have, such as a
/// misspelled name.
pub fn unknown_sender_groups(options: &Options) -> BTreeSet<String> {
  options
    .transfers
    .download
    .received
    .from
    .iter()
    .filter(|group| !options.transfers.groups.contains_key(*group))
    .cloned()
    .collect()
}

/// Who our user info tells peers may send us files unasked, as the peer protocol counts it: 0 no
/// one, 1 everyone, 2 our buddies, when they are all every group of
/// `transfers.download.received.from` holds by its rules, and 3 some users we permit, for any
/// others. A group the configuration does not have counts as none.
pub fn upload_permitted(options: &Options) -> u32 {
  let transfers = &options.transfers;
  let from = &transfers.download.received.from;
  let groups: Vec<&Group> = from
    .iter()
    .filter_map(|name| transfers.groups.get(name))
    .collect();
  if groups.is_empty() {
    0
  } else if from.iter().any(|name| name == DEFAULT_GROUP) {
    1
  } else if groups
    .iter()
    .all(|group| group.rules() == [GroupRule::Buddies])
  {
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
  use reseek_config::{GroupUpload, SharesFewerThan};

  fn sharing(files: u32) -> Option<StatisticsSnapshot> {
    Some(StatisticsSnapshot {
      statistics: UserStatistics {
        upload_speed: 0,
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
    options.transfers.group_order = names.iter().map(|n| n.to_string()).collect();
  }

  /// The configured group `name`.
  fn group<'a>(options: &'a mut Options, name: &str) -> &'a mut Group {
    options.transfers.groups.get_mut(name).unwrap()
  }

  fn add(options: &mut Options, name: &str, group: Group) {
    options.transfers.groups.insert(name.into(), group);
  }

  /// A group that takes who shares fewer than `files` files, at `speed_limit` KiB/s.
  fn sharing_under(files: u32, speed_limit: u32) -> Group {
    Group {
      shares_fewer_than: SharesFewerThan {
        files: Some(files),
        directories: None,
      },
      upload: GroupUpload {
        speed_limit: Some(speed_limit),
        ..GroupUpload::default()
      },
      ..Group::default()
    }
  }

  /// Options where the leechers get 1 slot, 32 KiB/s and 10 files a day, `throttled` sets 50
  /// KiB/s and 1 slot, and `jazz` sets nothing.
  fn options() -> Options {
    let mut options = Options::default();
    let slow = |speed_limit| GroupUpload {
      slots: Some(Slots::from(1)),
      speed_limit: Some(speed_limit),
      ..GroupUpload::default()
    };
    let leechers = group(&mut options, "leechers");
    leechers.upload = slow(32);
    leechers.upload.limits.daily.files = Some(10);
    let throttled = Group {
      upload: slow(50),
      ..Group::default()
    };
    add(&mut options, "throttled", throttled);
    add(&mut options, "jazz", Group::default());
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
    assert_eq!(names(&leecher), ["leechers", "jazz", "gone"]);
    assert_eq!(
      (leecher.queue.as_str(), leecher.speed.as_str()),
      ("leechers", "leechers"),
      "jazz sets nothing, so it changes nothing"
    );
    assert_eq!(leecher.limits.daily.files, Some(10));
    assert_eq!(
      leecher.share_groups(),
      ["jazz", "leechers"].map(String::from).into(),
      "a group the configuration lacks gives nothing"
    );

    let buddy = place(&options, &facts, true, None);
    assert_eq!(
      (buddy.queue.as_str(), buddy.speed.as_str()),
      ("buddies", "buddies"),
      "the buddies' own slots and speed are above the leechers'"
    );
    let uploads = buddy.uploads(&options);
    assert_eq!(uploads.speed_limit, None, "the buddies' 0 is no limit");
    assert_eq!(uploads.slots, None, "and every slot");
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
    assert_eq!(above.uploads(&options).speed_limit, Some(50));
  }

  #[test]
  fn a_fresh_configuration_places_privileged_users_buddies_and_leechers() {
    let mut options = Options::default();
    options.transfers.upload.speed_limit = Some(500);
    let everything = Facts {
      privileged: true,
      statistics: sharing(0),
      ..Facts::default()
    };
    let privileged = place(&options, &everything, true, None);
    assert_eq!(names(&privileged), ["privileged", "buddies", "leechers"]);
    assert_eq!(privileged.highest(), "privileged");
    let uploads = privileged.uploads(&options);
    assert_eq!(
      (uploads.queue_group.as_str(), uploads.slots),
      ("privileged", None)
    );
    assert_eq!(
      (uploads.speed_limit_group.as_str(), uploads.speed_limit),
      ("privileged", None)
    );
    assert_eq!(uploads.limits.len(), LIMIT_FIELDS.len());
    assert!(
      uploads.limits.iter().all(|limit| limit.limit.is_none()),
      "no global limit holds them either"
    );

    let nobody = Facts {
      statistics: sharing(0),
      ..Facts::default()
    };
    let buddy = place(&options, &nobody, true, None);
    assert_eq!(names(&buddy), ["buddies", "leechers"]);
    assert_eq!(buddy.queue, "buddies");
    let leecher = place(&options, &nobody, false, None);
    assert_eq!(names(&leecher), ["leechers"]);
    assert_eq!(
      (leecher.queue.as_str(), leecher.speed.as_str()),
      ("default", "default"),
      "a leecher waits with everyone until the group sets something"
    );
    let unknown = place(&options, &Facts::default(), false, None);
    assert!(unknown.groups.is_empty(), "unknown shares are not less");
  }

  #[test]
  fn a_privileged_user_is_held_to_a_group_above_and_to_the_groups_own_settings() {
    let mut options = options();
    order(&mut options, &["leechers", "privileged", "buddies"]);
    let facts = Facts {
      privileged: true,
      statistics: sharing(0),
      ..Facts::default()
    };
    let placed = place(&options, &facts, false, None);
    assert_eq!(
      (placed.queue.as_str(), placed.speed.as_str()),
      ("leechers", "leechers")
    );
    assert_eq!(placed.limits.daily.files, Some(10));
    assert_eq!(placed.highest(), "leechers");

    let upload = &mut group(&mut options, "privileged").upload;
    upload.slots = Some(Slots::from(2));
    upload.limits.daily.files = Some(3);
    order(&mut options, &["privileged", "leechers"]);
    let placed = place(&options, &facts, false, None);
    assert_eq!(placed.uploads(&options).slots, Some(2));
    assert_eq!(placed.limits.daily.files, Some(3));
  }

  #[test]
  fn each_bound_on_what_a_user_shares_is_its_own_and_moves_them_when_crossed() {
    let mut options = Options::default();
    add(&mut options, "nothing", sharing_under(1, 10));
    add(&mut options, "little", sharing_under(1000, 20));
    order(&mut options, &["nothing", "little"]);
    options.transfers.groups.remove("leechers");
    let facts = |files| Facts {
      statistics: sharing(files),
      ..Facts::default()
    };
    let placed = |files| place(&options, &facts(files), false, None);
    assert_eq!(names(&placed(0)), ["nothing", "little"]);
    assert_eq!(placed(0).uploads(&options).speed_limit, Some(10));
    assert_eq!(names(&placed(500)), ["little"]);
    assert_eq!(placed(500).uploads(&options).speed_limit, Some(20));
    assert!(placed(1000).groups.is_empty());

    let moved = |before, after| moves(&options, &facts(before), &facts(after));
    assert!(moved(0, 500), "out of the lower bound's group alone");
    assert!(moved(500, 1000) && moved(1000, 999));
    assert!(!moved(1, 999) && !moved(1000, 5000));
  }

  #[test]
  fn a_group_holds_who_any_of_its_rules_names_and_says_which() {
    let mut options = Options::default();
    let mut friends = sharing_under(1, 5);
    friends.buddies = true;
    friends.countries = vec!["SE".into()];
    add(&mut options, "friends", friends);
    order(&mut options, &["friends"]);
    let rules = |facts: &Facts, buddy, country| {
      let placed = place(&options, facts, buddy, country);
      let friends = placed.groups.into_iter().find(|g| g.name == "friends");
      friends.map(|group| group.rules).unwrap_or_default()
    };
    let nothing = Facts::default();
    assert_eq!(rules(&nothing, false, None), []);
    assert_eq!(rules(&nothing, true, None), [GroupRule::Buddies]);
    assert_eq!(rules(&nothing, false, Some("SE")), [GroupRule::Countries]);
    let everything = Facts {
      privileged: true,
      statistics: sharing(0),
      memberships: vec!["friends".into()],
      ..Facts::default()
    };
    assert_eq!(
      rules(&everything, true, Some("SE")),
      [
        GroupRule::Manual,
        GroupRule::Buddies,
        GroupRule::SharesFewerThan,
        GroupRule::Countries
      ],
      "the group has no rule for privileges"
    );
  }

  #[test]
  fn a_share_listed_for_a_group_that_shows_it_to_no_one_is_found() {
    let mut options = options();
    options.shares.visible_to = [
      (
        "Rare".to_string(),
        ["buddies", "jazz", "Jazz", "leechers", "default"]
          .map(String::from)
          .to_vec(),
      ),
      ("Live".to_string(), Vec::new()),
    ]
    .into();
    let pair = |alias: &str, group: &str| (alias.to_string(), group.to_string());
    assert_eq!(
      unknown_share_groups(&options),
      [pair("Rare", "Jazz"), pair("Rare", "default")].into()
    );
  }

  #[test]
  fn a_group_the_configuration_lacks_is_found_among_those_who_may_send_files() {
    let mut options = options();
    options.transfers.download.received.from = [
      "default",
      "buddies",
      "leechers",
      "privileged",
      "jazz",
      "budies",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
      unknown_sender_groups(&options),
      ["budies".to_string()].into()
    );
  }

  #[test]
  fn our_buddies_may_send_files_through_a_group_of_any_name_that_holds_only_them() {
    let mut options = options();
    let mates = Group {
      buddies: true,
      ..Group::default()
    };
    add(&mut options, "mates", mates);
    let mut told = |from: &[&str]| {
      options.transfers.download.received.from = from.iter().map(ToString::to_string).collect();
      upload_permitted(&options)
    };
    assert_eq!(told(&[]), 0);
    assert_eq!(told(&["budies"]), 0);
    assert_eq!(told(&["buddies", "default"]), 1);
    assert_eq!(told(&["buddies", "mates"]), 2);
    assert_eq!(told(&["buddies", "jazz"]), 3);
    assert_eq!(told(&["leechers"]), 3);
  }

  #[test]
  fn everyone_holds_what_no_group_sets() {
    let mut options = Options::default();
    group(&mut options, "default").upload.speed_limit = Some(100);
    let facts = Facts {
      memberships: vec!["gone".into()],
      statistics: sharing(10),
      ..Facts::default()
    };
    let placed = place(&options, &facts, false, None);
    assert_eq!(
      (placed.queue.as_str(), placed.speed.as_str()),
      ("default", "default")
    );
    assert_eq!(placed.uploads(&options).speed_limit, Some(100));
    assert!(placed.uploads(&options).limits.is_empty());
    assert!(placed.groups.iter().all(|g| !g.defined));
    assert_eq!(placed.highest(), "default");
    assert!(placed.share_groups().is_empty());
    assert!(placed.is_in("default"), "everyone is in default");
    assert!(!placed.is_in("leechers"));
  }

  /// A group that holds the users of `countries` and tells them `answers`.
  fn of_countries(countries: &[&str], answers: GroupAnswers) -> Group {
    Group {
      countries: countries.iter().map(ToString::to_string).collect(),
      answers,
      ..Group::default()
    }
  }

  fn from_group<T>(value: T, group: &str) -> Option<Answer<T>> {
    Some(Answer {
      value,
      group: Some(group.to_string()),
    })
  }

  #[test]
  fn a_member_by_country_alone_sees_no_share_and_is_taken_as_anyone_there() {
    let mut options = options();
    let mut nordic = of_countries(&["SE", "no"], GroupAnswers::default());
    nordic.upload.speed_limit = Some(20);
    add(&mut options, "nordic", nordic);
    let nobody = Facts::default();
    for country in ["SE", "NO"] {
      let placed = place(&options, &nobody, false, Some(country));
      assert_eq!(names(&placed), ["nordic"]);
      assert_eq!(placed.uploads(&options).speed_limit, Some(20));
      assert!(placed.share_groups().is_empty());
      assert!(!placed.goes_by_name());
    }
    for country in [None, Some("DK")] {
      assert!(place(&options, &nobody, false, country).groups.is_empty());
    }
    let put_there = Facts {
      memberships: vec!["nordic".into()],
      ..Facts::default()
    };
    for country in [None, Some("SE")] {
      let placed = place(&options, &put_there, false, country);
      assert_eq!(names(&placed), ["nordic"], "once");
      assert_eq!(placed.share_groups(), ["nordic".to_string()].into());
      assert!(placed.goes_by_name());
    }
  }

  #[test]
  fn each_answer_comes_from_the_highest_group_that_sets_it_none_and_real_included() {
    let mut options = options();
    group(&mut options, "buddies").answers = GroupAnswers {
      description: Some(String::new()),
      upload_slots: Some(Figure::Real),
      ..GroupAnswers::default()
    };
    group(&mut options, "leechers").answers = GroupAnswers {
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
    add(&mut options, "nordic", of_countries(&["SE"], everything));
    let facts = Facts {
      privileged: true,
      statistics: sharing(0),
      ..Facts::default()
    };
    let told = |options: &Options, facts: &Facts, buddy, country| {
      answers(options, &place(options, facts, buddy, country))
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

  /// The answer told whatever group a user is in.
  fn not_set<T>(value: T) -> Option<Answer<T>> {
    Some(Answer { value, group: None })
  }

  /// A group that blocks its members from `scopes` and tells them `answers`.
  fn blocking(scopes: &[BlockScope], answers: GroupAnswers) -> Group {
    Group {
      blocked_from: scopes.iter().map(ToString::to_string).collect(),
      answers,
      ..Group::default()
    }
  }

  #[test]
  fn a_member_of_a_blocking_group_is_blocked_from_its_scopes_alone() {
    let mut options = options();
    let mut nordic = blocking(&[BlockScope::Uploads], GroupAnswers::default());
    nordic.countries = vec!["SE".into()];
    add(&mut options, "nordic", nordic);
    let quiet = blocking(
      &[BlockScope::Searches, BlockScope::Browse],
      GroupAnswers::default(),
    );
    add(&mut options, "quiet", quiet);
    let member = Facts {
      memberships: vec!["quiet".into()],
      ..Facts::default()
    };
    let unknown = || -> Option<String> { panic!("no group blocking from it goes by country") };
    let blocks = |scope, facts: &Facts, country: Option<&str>| {
      group_blocks(&options, scope, facts, false, || country.map(String::from))
    };
    assert!(group_blocks(
      &options,
      BlockScope::Searches,
      &member,
      false,
      unknown
    ));
    assert!(blocks(BlockScope::Browse, &member, None));
    assert!(!blocks(BlockScope::Messages, &member, None));
    assert!(!blocks(BlockScope::Searches, &Facts::default(), None));

    assert!(blocks(BlockScope::Uploads, &Facts::default(), Some("SE")));
    assert!(
      !blocks(BlockScope::Uploads, &Facts::default(), None),
      "no country without an address"
    );
    assert!(!blocks(BlockScope::Uploads, &member, Some("DK")));
  }

  #[test]
  fn a_blocked_user_is_told_their_blocking_groups_answers_over_the_blocks() {
    let mut options = options();
    options.blocking.refusal_reason = "blocked".into();
    let told = |options: &Options, facts: &Facts| {
      blocked_answers(options, &place(options, facts, false, None))
    };
    let defaults = Answers {
      upload_slots: not_set(Figure::Fixed(0)),
      free_slot: not_set(FreeSlot::No),
      queue_length: not_set(Figure::Fixed(LARGEST_FIGURE)),
      refusal_reason: not_set("blocked".to_string()),
      ..Answers::default()
    };
    assert_eq!(
      told(&options, &Facts::default()),
      defaults,
      "in no blocking group"
    );

    let jazz = GroupAnswers {
      description: Some("jazz only".into()),
      upload_slots: Some(Figure::Fixed(4)),
      ..GroupAnswers::default()
    };
    group(&mut options, "jazz").answers = jazz;
    add(
      &mut options,
      "israel",
      blocking(
        &[BlockScope::Uploads],
        GroupAnswers {
          description: Some("{{group}}".into()),
          refusal_reason: Some("not here".into()),
          ..GroupAnswers::default()
        },
      ),
    );
    add(
      &mut options,
      "late",
      blocking(
        &[BlockScope::Uploads],
        GroupAnswers {
          refusal_reason: Some("too late".into()),
          free_slot: Some(FreeSlot::Real),
          ..GroupAnswers::default()
        },
      ),
    );
    add(
      &mut options,
      "silent",
      blocking(
        &[BlockScope::Searches],
        GroupAnswers {
          queue_length: Some(Figure::Real),
          ..GroupAnswers::default()
        },
      ),
    );
    order(&mut options, &["jazz", "israel", "late", "silent"]);
    let facts = Facts {
      memberships: ["jazz", "israel", "late", "silent"]
        .map(String::from)
        .into(),
      ..Facts::default()
    };
    assert_eq!(
      told(&options, &facts),
      Answers {
        description: from_group("{{group}}".into(), "israel"),
        free_slot: from_group(FreeSlot::Real, "late"),
        refusal_reason: from_group("not here".into(), "israel"),
        ..defaults
      },
      "a group that does not block from uploads counts for nothing"
    );
  }
}
