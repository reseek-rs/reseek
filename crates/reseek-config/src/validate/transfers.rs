//! Uploads, downloads and the user groups: slots, speeds, retries, where downloads go
//! and the groups' names, order, answers and blocks.

use std::time::Duration;

use super::Report;
use super::fields::{
  at_least, block_scope, country_code, duration_at_least, is_regex, optional_at_least, range,
  refusal_reason,
};
use super::paths::readable_file;
use crate::mode::to_unix_file_mode;
use crate::safety::{non_traversing, relative_everywhere};
use crate::{
  DEFAULT_GROUP, Destination, Figure, Group, GroupAnswers, GroupPicture, LARGEST_FIGURE, Transfers,
  is_group_name,
};

pub(super) fn check(transfers: &Transfers, report: &mut Report) {
  let upload = &transfers.upload;
  report.check(
    "transfers.upload.slots",
    at_least("transfers.upload.slots", upload.slots, 1),
  );
  check_speed("transfers.upload.speed_limit", upload.speed_limit, report);
  check_speed(
    "transfers.upload.alt_speed_limit",
    upload.alt_speed_limit,
    report,
  );

  let download = &transfers.download;
  report.check(
    "transfers.download.slots",
    optional_at_least("transfers.download.slots", download.slots, 1),
  );
  check_speed(
    "transfers.download.speed_limit",
    download.speed_limit,
    report,
  );
  check_speed(
    "transfers.download.alt_speed_limit",
    download.alt_speed_limit,
    report,
  );
  let retry = &download.retry;
  report.check(
    "transfers.download.retry.attempts",
    at_least("transfers.download.retry.attempts", retry.attempts, 1),
  );
  report.check(
    "transfers.download.retry.delay",
    duration_at_least(
      "transfers.download.retry.delay",
      retry.delay,
      Duration::from_secs(1),
    ),
  );
  report.check(
    "transfers.download.retry.max_delay",
    duration_at_least(
      "transfers.download.retry.max_delay",
      retry.max_delay,
      Duration::from_secs(30),
    ),
  );
  check_destination(&download.destination, report);
  for pattern in &download.filters {
    if !is_regex(pattern, false) {
      report.add(
        "transfers.download.filters",
        format!("The download filter {pattern} is not a valid regular expression."),
      );
    }
  }

  check_order(&transfers.group_order, report);
  if !transfers.groups.contains_key(DEFAULT_GROUP) {
    report.add(
      &format!("transfers.groups.{DEFAULT_GROUP}"),
      format!("The group '{DEFAULT_GROUP}' is everyone and cannot be removed."),
    );
  }
  for (name, group) in &transfers.groups {
    check_group(name, group, report);
  }
}

/// The name of a group, its rules and its answers, each problem under the group's key.
fn check_group(name: &str, group: &Group, report: &mut Report) {
  let key = &format!("transfers.groups.{name}");
  if !is_group_name(name) {
    report.add(
      key,
      format!("The group name '{name}' must be 1 to 32 characters from a-z, 0-9, _ and -."),
    );
  }
  if name == DEFAULT_GROUP {
    let only_uploads = Group {
      upload: group.upload.clone(),
      ..Group::default()
    };
    if *group != only_uploads {
      report.add(
        key,
        format!("The group '{name}' is everyone, so it takes only upload settings."),
      );
    }
    return;
  }
  let bound = &group.shares_fewer_than;
  for (field, least) in [("files", bound.files), ("directories", bound.directories)] {
    let field = format!("{key}.shares_fewer_than.{field}");
    report.check(key, optional_at_least(&field, least, 1));
  }
  for code in &group.countries {
    report.check(key, country_code(&format!("{key}.countries"), code));
  }
  for scope in &group.blocked_from {
    report.check(key, block_scope(&format!("{key}.blocked_from"), scope));
  }
  for message in answer_problems(&format!("{key}.answers"), &group.answers) {
    report.add(key, message);
  }
}

/// What is wrong with a group's answers. `section` is where they are, for the messages. A variable
/// no template knows is no problem.
fn answer_problems(section: &str, answers: &GroupAnswers) -> Vec<String> {
  let mut problems = Vec::new();
  if let Some(GroupPicture::File(path)) = &answers.picture
    && let Err(message) = readable_file(&format!("{section}.picture"), path)
  {
    problems.push(message);
  }
  for (field, figure, min, max) in [
    ("upload_slots", answers.upload_slots, 0, LARGEST_FIGURE),
    ("queue_length", answers.queue_length, 0, LARGEST_FIGURE),
    // told in bytes per second
    (
      "upload_speed",
      answers.upload_speed,
      0,
      LARGEST_FIGURE / 1024,
    ),
    ("queue_place", answers.queue_place, 1, LARGEST_FIGURE),
  ] {
    if let Some(Figure::Fixed(number)) = figure
      && let Err(message) = range(&format!("{section}.{field}"), number, min, max)
    {
      problems.push(message);
    }
  }
  if let Some(reason) = &answers.refusal_reason
    && let Err(message) = refusal_reason(&format!("{section}.refusal_reason"), reason)
  {
    problems.push(message);
  }
  problems
}

/// A speed limit, when set, is at least 1 KiB/s; no limit is the option left unset.
pub(super) fn check_speed(key: &str, limit: Option<u32>, report: &mut Report) {
  if limit == Some(0) {
    report.add(
      key,
      format!("The field {key} must be at least 1 KiB/s. Leave it unset for no limit."),
    );
  }
}

/// The order holds each group once and never `default`, always last. A name no group has is passed
/// over, so a group and the order can be changed in separate files one after the other.
fn check_order(order: &[String], report: &mut Report) {
  let key = "transfers.group_order";
  for (at, name) in order.iter().enumerate() {
    if name == DEFAULT_GROUP {
      report.add(
        key,
        format!("The group '{name}' always goes last; leave it out of {key}."),
      );
    } else if order[..at].contains(name) {
      report.add(key, format!("The group '{name}' is listed twice in {key}."));
    }
  }
}

fn check_destination(destination: &Destination, report: &mut Report) {
  let key = "transfers.download.destination.subdirectory";
  if let Some(subdirectory) = &destination.subdirectory {
    if subdirectory.is_empty() {
      report.add(
        key,
        format!("The field {key} must contain at least one character."),
      );
    } else if subdirectory.trim().is_empty() {
      report.add(
        key,
        format!("The field {key} must not contain only whitespace."),
      );
    } else {
      report.check(key, relative_everywhere(key, subdirectory));
      report.check(key, non_traversing(key, subdirectory));
    }
  }
  let key = "transfers.download.destination.permissions.mode";
  if let Some(mode) = &destination.permissions.mode
    && to_unix_file_mode(mode).is_err()
  {
    report.add(
      key,
      format!(
        "The field {key} is invalid. Specify a three- or four-character string consisting of \
         only 0-7 (chmod syntax, [0]000-[7]777, inclusive)."
      ),
    );
  }
}

#[cfg(test)]
mod tests {
  use api_types::users::blocking::BlockScope;

  use super::*;
  use crate::SharesFewerThan;
  use crate::enums::GroupColor;

  fn problems(transfers: &Transfers) -> Vec<(String, String)> {
    let mut report = Report::default();
    check(transfers, &mut report);
    report.0.into_iter().map(|i| (i.key, i.message)).collect()
  }

  /// The default configuration with a group `name`
  fn with_group(name: &str, group: Group) -> Transfers {
    let mut transfers = Transfers::default();
    transfers.groups.insert(name.into(), group);
    transfers
  }

  #[test]
  fn group_names_are_words() {
    assert_eq!(problems(&with_group("friends", Group::default())), []);
    assert_eq!(
      problems(&with_group("Close friends", Group::default())),
      [(
        "transfers.groups.Close friends".to_string(),
        "The group name 'Close friends' must be 1 to 32 characters from a-z, 0-9, _ and -."
          .to_string()
      )]
    );
  }

  #[test]
  fn everyone_is_a_group_with_upload_settings_only() {
    let mut transfers = Transfers::default();
    let everyone = transfers.groups.get_mut(DEFAULT_GROUP).unwrap();
    everyone.upload.speed_limit = Some(5);
    assert_eq!(problems(&transfers), []);
    let refused = [
      Group {
        buddies: true,
        ..Group::default()
      },
      Group {
        countries: vec!["SE".into()],
        ..Group::default()
      },
      Group {
        answers: GroupAnswers {
          description: Some("hi".into()),
          ..GroupAnswers::default()
        },
        ..Group::default()
      },
      Group {
        color: GroupColor::Red,
        ..Group::default()
      },
      // it would block everyone
      Group {
        blocked_from: vec!["uploads".into()],
        ..Group::default()
      },
    ];
    for group in refused {
      let found = problems(&with_group(DEFAULT_GROUP, group.clone()));
      assert_eq!(
        found,
        [(
          "transfers.groups.default".to_string(),
          "The group 'default' is everyone, so it takes only upload settings.".to_string()
        )],
        "{group:?}"
      );
    }
    transfers.groups.remove(DEFAULT_GROUP);
    assert_eq!(problems(&transfers).len(), 1, "it cannot be removed");
  }

  #[test]
  fn the_order_lists_known_groups_once() {
    let mut transfers = Transfers::default();
    assert!(problems(&transfers).is_empty(), "the default order");
    transfers.group_order = ["leechers", "default", "leechers", "gone"]
      .map(String::from)
      .into();
    let messages: Vec<String> = problems(&transfers).into_iter().map(|(_, m)| m).collect();
    assert_eq!(
      messages,
      [
        "The group 'default' always goes last; leave it out of transfers.group_order.",
        "The group 'leechers' is listed twice in transfers.group_order.",
      ],
      "a name no group has is passed over, and a group can be left out"
    );
  }

  #[test]
  fn the_rules_of_a_group_can_hold_for_someone() {
    let countries = |codes: &[&str]| Group {
      countries: codes.iter().map(ToString::to_string).collect(),
      ..Group::default()
    };
    assert_eq!(
      problems(&with_group("nordic", countries(&["SE", "no"]))),
      []
    );
    let codes = countries(&["SE", "Sweden", "", "S1"]);
    let found = problems(&with_group("nordic", codes));
    assert_eq!(found.len(), 3, "{found:?}");
    let shares = |files, directories| Group {
      shares_fewer_than: SharesFewerThan { files, directories },
      ..Group::default()
    };
    assert_eq!(problems(&with_group("small", shares(Some(1), None))), []);
    let less_than_none = problems(&with_group("nordic", shares(Some(0), Some(0))));
    assert_eq!(less_than_none.len(), 2, "{less_than_none:?}");
    for (key, _) in found.iter().chain(&less_than_none) {
      assert_eq!(key, "transfers.groups.nordic");
    }
  }

  #[test]
  fn a_group_blocks_from_scopes_by_their_names() {
    let blocking = |scopes: &[&str]| Group {
      blocked_from: scopes.iter().map(ToString::to_string).collect(),
      ..Group::default()
    };
    let every: Vec<String> = BlockScope::ALL.iter().map(ToString::to_string).collect();
    let every: Vec<&str> = every.iter().map(String::as_str).collect();
    assert_eq!(problems(&with_group("israel", blocking(&every))), []);
    assert_eq!(
      problems(&with_group("israel", blocking(&["uploads", "everything"]))),
      [(
        "transfers.groups.israel".to_string(),
        "The scope 'everything' in transfers.groups.israel.blocked_from is not one of uploads, \
         searches, browse, messages, rooms, downloads, distributed."
          .to_string()
      )]
    );
  }

  #[test]
  fn answers_refuse_what_cannot_be_told_and_keep_unknown_variables() {
    let told = |answers| {
      let group = Group {
        answers,
        ..Group::default()
      };
      problems(&with_group("friends", group))
    };
    let answers = GroupAnswers {
      description: Some("{{nope}} {{ {{user".into()),
      refusal_reason: Some("{{nope}}".into()),
      upload_slots: Some(Figure::Fixed(LARGEST_FIGURE)),
      queue_length: Some(Figure::Fixed(0)),
      queue_place: Some(Figure::Real),
      picture: Some(GroupPicture::None),
      ..GroupAnswers::default()
    };
    assert_eq!(told(answers), []);

    let found = told(GroupAnswers {
      picture: Some(GroupPicture::File("/nowhere/friends.jpg".into())),
      upload_slots: Some(Figure::Fixed(LARGEST_FIGURE + 1)),
      upload_speed: Some(Figure::Fixed(LARGEST_FIGURE / 1024 + 1)),
      queue_place: Some(Figure::Fixed(0)),
      refusal_reason: Some(" ".into()),
      ..GroupAnswers::default()
    });
    let fields = [
      "picture",
      "upload_slots",
      "upload_speed",
      "queue_place",
      "refusal_reason",
    ];
    let friends = "transfers.groups.friends";
    assert_eq!(found.len(), fields.len(), "{found:?}");
    for (field, (key, message)) in fields.iter().zip(&found) {
      assert_eq!(key, friends, "an entry's problems go by its key");
      assert!(
        message.contains(&format!("{friends}.answers.{field} ")),
        "{message}"
      );
    }
  }

  #[test]
  fn the_destination_is_a_safe_relative_template() {
    let mut transfers = Transfers::default();
    assert!(problems(&transfers).is_empty(), "the default template");
    for (subdirectory, expected) in [
      ("", "must contain at least one character"),
      ("  ", "must not contain only whitespace"),
      ("/abs", "must be a relative path on all operating systems."),
      (
        "C:\\abs",
        "must be a relative path on all operating systems.",
      ),
      ("${SOURCE_USERNAME}/..", "unsafe path traversal segments"),
    ] {
      transfers.download.destination.subdirectory = Some(subdirectory.into());
      let found = problems(&transfers);
      assert!(found[0].1.contains(expected), "{subdirectory}: {found:?}");
    }
    transfers.download.destination.subdirectory = None;
    transfers.download.destination.permissions.mode = Some("0644".into());
    assert!(problems(&transfers).is_empty());
    transfers.download.destination.permissions.mode = Some("rw-r--r--".into());
    assert_eq!(problems(&transfers).len(), 1);
  }
}
