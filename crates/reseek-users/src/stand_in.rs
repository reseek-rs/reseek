//! A user made up for a preview, in the groups chosen for them or blocked. What they get
//! and are told is resolved as it is for a real user, and no real user is looked up.

use std::collections::BTreeSet;

use api_types::users::GroupRule;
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
  /// they are blocked from everything
  pub blocked: bool,
}

impl StandIn {
  /// A user in `chosen` under `options`, in whatever order and however often each is named, or
  /// one `blocked` from everything, for whom they count for nothing.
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
      blocked,
    })
  }
}
