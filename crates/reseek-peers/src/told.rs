//! What one user asking is told of this account in place of what everyone is told: the settings of
//! their groups' answers over our profile and the real figures. The made-up figures are only ever
//! told. The slots, the queue and the limits an upload gets are the upload engine's, which reads
//! none of them.

use std::net::IpAddr;

use api_types::users::blocking::BlockScope;
use reseek_config::enums::FreeSlot;
use reseek_config::{BLACKLISTED_GROUP, Figure, GroupPicture, Options};
use reseek_shares::SharedCounts;
use reseek_transfer_records::sent::Sent;
use reseek_uploads::Forecast;
use reseek_users::{Answer, Answers, Asker, Placement, StandIn, answers};

use crate::template::{self, Variables};
use crate::{Edges, Sources, profile};

/// Bytes in a KiB, which the made-up upload speed is set in and told in bytes.
const KIB: u32 = 1024;

/// The upload figures a user is told, the same in our user info and in a search's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Figures {
  pub(crate) slots: u32,
  pub(crate) free_slot: bool,
  pub(crate) queue_length: u32,
}

/// Where a user is told from.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Asked<'a> {
  /// a request from this address in the user's name, which is confirmed before it counts as theirs
  From(IpAddr),
  /// a preview, for the user themselves at the address known for them
  Preview(Option<IpAddr>),
  /// a preview for a user made up, of whom nothing is looked up by name or address
  StandIn(&'a StandIn),
}

impl Asked<'_> {
  fn address(self) -> Option<IpAddr> {
    match self {
      Self::From(address) => Some(address),
      Self::Preview(address) => address,
      Self::StandIn(_) => None,
    }
  }
}

/// A user asking, and what their groups are told.
pub(crate) struct Told<'a> {
  edges: &'a Edges,
  options: &'a Options,
  username: &'a str,
  from: Asked<'a>,
  /// the group they are told they are in
  group: &'a str,
  /// the group whose queue the real figures are of, `None` for a blocked user, who waits in none
  queue: Option<&'a str>,
  answers: Answers,
}

impl<'a> Told<'a> {
  /// What `username`, blocked from uploads and asking from `from`, is told under `options`. The
  /// real figures are those of everyone, since a blocked user's groups count for nothing.
  pub(crate) fn blocked(
    edges: &'a Edges,
    options: &'a Options,
    username: &'a str,
    from: Asked<'a>,
  ) -> Self {
    Self {
      edges,
      options,
      username,
      from,
      group: BLACKLISTED_GROUP,
      queue: None,
      answers: answers(options, Asker::Blocked),
    }
  }

  /// What `username`, asking from `from` and placed in the groups of `placement`, is told under
  /// `options`.
  pub(crate) fn placed(
    edges: &'a Edges,
    options: &'a Options,
    username: &'a str,
    from: Asked<'a>,
    placement: &'a Placement,
  ) -> Self {
    Self {
      edges,
      options,
      username,
      from,
      group: placement.highest(options),
      queue: Some(&placement.queue),
      answers: answers(options, Asker::In(placement)),
    }
  }

  /// The upload figures, each made up or as the queue has it now.
  pub(crate) fn figures(&self) -> Figures {
    let uploads = self.edges.uploads();
    let real = match self.queue {
      Some(queue) => uploads.forecast_in(queue),
      None => uploads.default_forecast(),
    };
    figures(&self.answers, &real)
  }

  /// The upload speed in bytes per second, `real` unless one is made up.
  pub(crate) fn upload_speed(&self, real: u32) -> u32 {
    figure(self.answers.upload_speed.as_ref(), KIB, real)
  }

  /// The place in the queue of a file whose place is `real`. A file the queue does not hold has
  /// none, unless one is made up for a blocked user, whose files it never holds.
  pub(crate) fn queue_place(&self, real: Option<u32>) -> Option<u32> {
    match (&self.answers.queue_place, real) {
      (answer, Some(real)) => Some(figure(answer.as_ref(), 1, real)),
      (Some(answer), None) if self.queue.is_none() => match answer.value {
        Figure::Fixed(place) => Some(place),
        Figure::Real => None,
      },
      (_, None) => None,
    }
  }

  /// The profile text, naming the figures told beside it, `figures`.
  pub(crate) async fn description(&self, figures: Figures) -> String {
    let template = self
      .answers
      .description
      .as_ref()
      .map_or(&self.options.soulseek.description, |answer| &answer.value);
    self.render(template, || figures).await
  }

  /// The profile picture's bytes, `None` without one or when it could not be read.
  pub(crate) async fn picture(&self) -> Option<Vec<u8>> {
    match self.answers.picture.as_ref().map(|answer| &answer.value) {
      Some(GroupPicture::None) => None,
      Some(GroupPicture::File(path)) => profile::read_picture(path).await,
      None => profile::picture(self.options).await,
    }
  }

  /// The reason a download is refused, `built_in` unless their groups set one.
  pub(crate) async fn refusal_reason(&self, built_in: &str) -> String {
    match &self.answers.refusal_reason {
      Some(answer) if !answer.value.is_empty() => {
        self.render(&answer.value, || self.figures()).await
      }
      _ => built_in.to_string(),
    }
  }

  /// `template` with its variables replaced. What they stand for is worked out only for a text
  /// that may have one.
  async fn render(&self, template: &str, figures: impl FnOnce() -> Figures) -> String {
    if !template::may_have_variables(template) {
      return template.to_string();
    }
    let edges = self.edges;
    let shared = self.shared().await;
    let country = self.country();
    let sent = edges.uploads().sent();
    // anyone can ask in any name, whatever groups the name is in, and is told only of their own
    let theirs = template::may_name_sent_to_user(template)
      && match self.from {
        Asked::From(address) => edges.users.is_at(self.username, address).await,
        Asked::Preview(_) => true,
        // the name can be our own, and nothing was sent to someone made up
        Asked::StandIn(_) => false,
      };
    let figures = figures();
    Variables {
      user: self.username,
      group: self.group,
      country: country.as_deref(),
      sent: sent.total(),
      people_sent_to: sent.people(),
      sent_to_user: if theirs {
        sent.to(self.username)
      } else {
        Sent::default()
      },
      shared,
      slots: figures.slots,
      free_slot: figures.free_slot,
      queue_length: figures.queue_length,
      time: chrono::Local::now().fixed_offset(),
    }
    .render(template)
  }

  /// The country they are told they are in.
  ///
  /// It comes from their address in the country database, or from the groups chosen for a user
  /// made up.
  pub(crate) fn country(&self) -> Option<String> {
    match self.from {
      Asked::StandIn(made_up) => made_up.country.clone(),
      from => self.edges.users.country_at(from.address()?),
    }
  }

  /// The group they are told they are in.
  pub(crate) fn group(&self) -> &str {
    self.group
  }

  /// The group each value of the profile comes from.
  pub(crate) fn sources(&self) -> Sources {
    let answers = &self.answers;
    Sources {
      description: group_of(answers.description.as_ref()),
      picture: group_of(answers.picture.as_ref()),
      upload_slots: group_of(answers.upload_slots.as_ref()),
      free_upload_slot: group_of(answers.free_slot.as_ref()),
      queue_length: group_of(answers.queue_length.as_ref()),
    }
  }

  /// The shares they see on a browse, which is none for a user blocked from it.
  async fn shared(&self) -> SharedCounts {
    let Edges { users, shares, .. } = self.edges;
    let blocked = match self.from {
      Asked::StandIn(made_up) => made_up.blocked,
      from => users.is_blocked(self.username, from.address(), BlockScope::Browse),
    };
    if blocked {
      return SharedCounts::default();
    }
    let sees = match self.from {
      Asked::From(address) => users.sees_from(self.username, address).await,
      Asked::Preview(_) => users.sees(self.username),
      Asked::StandIn(made_up) => made_up.placement.share_groups(),
    };
    shares.counts_seen_by(&shares.view(&sees))
  }
}

fn group_of<T>(answer: Option<&Answer<T>>) -> Option<String> {
  answer.map(|answer| answer.group.clone())
}

/// The figures `answers` give over the `real` ones.
fn figures(answers: &Answers, real: &Forecast) -> Figures {
  let free = real.free_slots > 0;
  Figures {
    slots: figure(answers.upload_slots.as_ref(), 1, real.total_slots),
    free_slot: match answers.free_slot.as_ref().map(|answer| answer.value) {
      Some(FreeSlot::Yes) => true,
      Some(FreeSlot::No) => false,
      Some(FreeSlot::Real) | None => free,
    },
    queue_length: figure(answers.queue_length.as_ref(), 1, real.queue_length),
  }
}

/// The figure `answer` makes up, in units of `unit`, else the `real` one.
fn figure(answer: Option<&Answer<Figure>>, unit: u32, real: u32) -> u32 {
  match answer.map(|answer| answer.value) {
    // the configuration refuses a figure this large
    Some(Figure::Fixed(number)) => number.saturating_mul(unit),
    Some(Figure::Real) | None => real,
  }
}
