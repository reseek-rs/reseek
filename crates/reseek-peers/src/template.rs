//! The variables in the texts other users are told: the profile text and the refusal reason.
//!
//! A variable is its name in double braces, `{{user}}`. Everything else stays as typed: single
//! braces, a name that is no variable, and braces with a space or nothing in them.
//!
//! [`TemplateVariable`] lists them, with the value of each.
//!
//! The sent figures cover the succeeded uploads `transfers.db` holds, so they drop when
//! `retention.transfers.purge_removed_after` deletes rows.

use std::borrow::Cow;

use api_types::users::TemplateVariable;
use bytesize::ByteSize;
use chrono::{DateTime, FixedOffset};
use reseek_shares::SharedCounts;
use reseek_transfer_records::sent::Sent;

const OPEN: &str = "{{";
const CLOSE: &str = "}}";

/// Whether `template` may name a variable, so one that cannot is told as it is.
pub(crate) fn may_have_variables(template: &str) -> bool {
  template.contains(OPEN)
}

/// Whether `template` may say what was sent to the user asking, which takes knowing that it is
/// them.
pub(crate) fn may_name_sent_to_user(template: &str) -> bool {
  template.contains("sent_to_user}}")
}

/// What the variables stand for in a text told to one user.
#[derive(Clone, Debug)]
pub struct Variables<'a> {
  /// the name of the user asking, as they gave it
  pub user: &'a str,
  /// the name of the group that sets the text, `default` when none does
  pub group: &'a str,
  /// their country as ISO 3166-1 alpha-2, `None` when it is not known
  pub country: Option<&'a str>,
  /// everything sent
  pub sent: Sent,
  /// how many users files were sent to
  pub people_sent_to: usize,
  /// what was sent to the user asking
  pub sent_to_user: Sent,
  /// the shares they see
  pub shared: SharedCounts,
  /// the upload slots they are told of
  pub slots: u32,
  /// whether they are told a slot is free
  pub free_slot: bool,
  /// the queue length they are told
  pub queue_length: u32,
  /// when they ask
  pub time: DateTime<FixedOffset>,
}

impl Variables<'_> {
  /// Replaces the variables in `template` with their values. A value is taken as it is, so
  /// braces in a user's name are never read as a variable.
  pub fn render(&self, template: &str) -> String {
    let mut text = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find(OPEN) {
      let (before, opened) = rest.split_at(at);
      text.push_str(before);
      if let Some((value, after)) = self.variable(opened) {
        text.push_str(&value);
        rest = after;
      } else {
        // one brace alone, since the next may open a variable, as in `{{{user}}}`
        text.push('{');
        rest = &opened[1..];
      }
    }
    text.push_str(rest);
    text
  }

  /// The value of the variable `opened` starts with, and what follows it; `None` when it starts
  /// with none.
  fn variable<'t>(&self, opened: &'t str) -> Option<(Cow<'_, str>, &'t str)> {
    let inside = opened.strip_prefix(OPEN)?;
    let end = inside.find(|c: char| !(c.is_ascii_lowercase() || c == '_'))?;
    let (name, closing) = inside.split_at(end);
    let after = closing.strip_prefix(CLOSE)?;
    // a name that is no variable stays as typed
    let variable = TemplateVariable::named(name)?;
    Some((self.value(variable), after))
  }

  fn value(&self, variable: TemplateVariable) -> Cow<'_, str> {
    match variable {
      TemplateVariable::User => self.user.into(),
      TemplateVariable::Group => self.group.into(),
      TemplateVariable::Country => self.country.unwrap_or("unknown").into(),
      TemplateVariable::Sent => size(self.sent.bytes),
      TemplateVariable::FilesSent => self.sent.files.to_string().into(),
      TemplateVariable::PeopleSentTo => self.people_sent_to.to_string().into(),
      TemplateVariable::SentToUser => size(self.sent_to_user.bytes),
      TemplateVariable::FilesSentToUser => self.sent_to_user.files.to_string().into(),
      TemplateVariable::SharedFiles => self.shared.files.to_string().into(),
      TemplateVariable::SharedFolders => self.shared.directories.to_string().into(),
      TemplateVariable::Slots => self.slots.to_string().into(),
      TemplateVariable::FreeSlot => Cow::Borrowed(if self.free_slot { "yes" } else { "no" }),
      TemplateVariable::QueueLength => self.queue_length.to_string().into(),
      TemplateVariable::Time => self.time.format("%Y-%m-%d %H:%M %:z").to_string().into(),
    }
  }
}

fn size(bytes: u64) -> Cow<'static, str> {
  ByteSize(bytes).display().iec().to_string().into()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn variables(user: &str) -> Variables<'_> {
    Variables {
      user,
      group: "friends",
      country: Some("SE"),
      sent: Sent {
        files: 3401,
        bytes: 3 << 39,
      },
      people_sent_to: 87,
      sent_to_user: Sent {
        files: 2,
        bytes: 1000,
      },
      shared: SharedCounts {
        directories: 12,
        files: 340,
      },
      slots: 4,
      free_slot: true,
      queue_length: 0,
      time: DateTime::parse_from_rfc3339("2026-01-02T15:04:05+01:00").unwrap(),
    }
  }

  #[test]
  fn every_variable_is_replaced_with_its_value() {
    let template = "{{user}} {{group}} {{country}}|{{sent}} {{files_sent}} {{people_sent_to}}|\
                    {{sent_to_user}} {{files_sent_to_user}}|{{shared_files}} {{shared_folders}}|\
                    {{slots}} {{free_slot}} {{queue_length}}|{{time}}";
    assert_eq!(
      variables("alice").render(template),
      "alice friends SE|1.5 TiB 3401 87|1000 B 2|340 12|4 yes 0|2026-01-02 15:04 +01:00"
    );
    let without = Variables {
      country: None,
      free_slot: false,
      ..variables("alice")
    };
    assert_eq!(without.render("{{country}} {{free_slot}}"), "unknown no");
  }

  #[test]
  fn what_is_no_variable_stays_as_typed() {
    for text in [
      "",
      "no variables",
      "{user} {} }} } {",
      "{{nope}} {{User}} {{ user }} {{user }} {{}}",
      "{{",
      "{{user",
      "{{user}",
      "{{us\ner}} {{\u{e9}}} {{\u{1f3b5}",
      "{{#if user}}{{/if}}",
    ] {
      assert_eq!(variables("alice").render(text), text);
    }
  }

  #[test]
  fn a_variable_is_found_beside_stray_braces() {
    for (template, text) in [
      ("{{{user}}}", "{alice}"),
      ("{{{{user}}}}", "{{alice}}"),
      ("{{user}}{{user}}", "alicealice"),
      ("{{user {{user}}", "{{user alice"),
      ("{{nope{{user}}}}", "{{nopealice}}"),
      ("\u{e9}{{user}}\u{1f3b5}", "\u{e9}alice\u{1f3b5}"),
    ] {
      assert_eq!(variables("alice").render(template), text, "{template}");
    }
  }

  #[test]
  fn braces_in_a_name_are_never_a_variable() {
    for name in ["{{sent}}", "{{user}}", "{{", "}}", "{", "sent"] {
      let variables = variables(name);
      assert_eq!(variables.render("hi {{user}}!"), format!("hi {name}!"));
      assert_eq!(
        variables.render("{{{user}}}"),
        format!("{{{name}}}"),
        "not with the braces around it either"
      );
    }
    assert_eq!(
      variables("{{se").render("{{user}}nt}}"),
      "{{sent}}",
      "nor with the text after it"
    );
  }
}
