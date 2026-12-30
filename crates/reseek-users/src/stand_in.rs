//! A user made up for a preview, in the groups chosen for them or blocked. What they get
//! and are told is resolved as it is for a real user, and no real user is looked up.

use std::collections::BTreeSet;

use api_types::users::GroupRule;
use api_types::users::blocking::BlockScope;
use reseek_config::Options;
use reseek_core::error::ServiceError;

use crate::groups::{self, Placement};

/// A user made up, in exactly the groups chosen for them.
#[derive(Clone, Debug, PartialEq)]
pub struct StandIn {
  /// the groups chosen, and what their uploads would get from them
  pub placement: Placement,
  /// the first country of the highest group chosen that lists any, `None` without one
  pub country: Option<String>,
  /// what they are blocked from: everything for one made up blocked, else what the groups chosen
  /// block their members from
  blocked_from: Vec<BlockScope>,
}

impl StandIn {
  /// A user in `chosen` under `options`, in whatever order and however often each is named, or
  /// one `blocked` from everything. Blocked from uploads, only the groups chosen that block from
  /// them count for what they are told.
  ///
  /// # Errors
  ///
  /// A 400 naming the first of `chosen` that `options` does not have.
  pub fn new(options: &Options, chosen: &[String], blocked: bool) -> Result<Self, ServiceError> {
    let transfers = &options.transfers;
    if let Some(unknown) = chosen
      .iter()
      .find(|name| !transfers.groups.contains_key(*name))
    {
      return Err(ServiceError::invalid(
        "Unknown group",
        format!("The configuration has no group '{unknown}'"),
      ));
    }
    let chosen: BTreeSet<&str> = chosen.iter().map(String::as_str).collect();
    let mut groups = transfers.ordered_groups();
    groups.retain(|(name, _)| chosen.contains(name));
    let country = groups
      .iter()
      .find_map(|(_, group)| group.countries.first())
      // a file may write it either way, and the country database in capitals
      .map(|code| code.to_ascii_uppercase());
    let blocked_from = if blocked {
      BlockScope::ALL.to_vec()
    } else {
      let blocks = |scope| groups.iter().any(|(_, group)| group.blocks(scope));
      BlockScope::ALL.into_iter().filter(|s| blocks(*s)).collect()
    };
    // the groups go in as chosen rather than by who is made up, which would leave out a chosen
    // group of another country and add one of the same that was not chosen
    let groups = groups
      .into_iter()
      .map(|(name, group)| {
        let mut rules = group.rules();
        if rules.is_empty() {
          rules.push(GroupRule::Manual);
        }
        groups::shown(name, Some(group), rules)
      })
      .collect();
    Ok(Self {
      placement: groups::place_in(options, groups),
      country,
      blocked_from,
    })
  }

  /// Whether they are blocked from `scope`.
  pub fn is_blocked(&self, scope: BlockScope) -> bool {
    self.blocked_from.contains(&scope)
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn one_made_up_in_a_blocking_group_is_blocked_from_its_scopes() {
    let mut options = Options::default();
    let quiet = options.transfers.groups.entry("quiet".into()).or_default();
    quiet.blocked_from = vec!["uploads".into()];
    let chosen =
      |names: &[&str]| -> Vec<String> { names.iter().map(ToString::to_string).collect() };
    let member = StandIn::new(&options, &chosen(&["quiet", "buddies"]), false).unwrap();
    assert!(member.is_blocked(BlockScope::Uploads));
    assert!(!member.is_blocked(BlockScope::Browse));
    let buddy = StandIn::new(&options, &chosen(&["buddies"]), false).unwrap();
    assert!(!buddy.is_blocked(BlockScope::Uploads));
    let blocked = StandIn::new(&options, &chosen(&["buddies"]), true).unwrap();
    assert!(BlockScope::ALL.iter().all(|s| blocked.is_blocked(*s)));
  }
}
