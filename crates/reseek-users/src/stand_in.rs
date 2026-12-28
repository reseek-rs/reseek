//! A user made up for a preview, in the groups chosen for them. What they get and are told is
//! resolved from those groups as it is for a real user, and no real user is looked up.

use std::collections::BTreeSet;

use reseek_config::{BLACKLISTED_GROUP, BUILTIN_GROUPS, DEFAULT_GROUP, Options, PRIVILEGED_GROUP};
use reseek_core::error::ServiceError;

use crate::groups::{self, Placement};

/// A user made up, in exactly the groups chosen for them.
#[derive(Clone, Debug, PartialEq)]
pub struct StandIn {
  /// the groups chosen, and what their uploads would get from them
  pub placement: Placement,
  /// the first country of the highest group by country chosen, `None` without one
  pub country: Option<String>,
  /// `blacklisted` was chosen, so they are blocked from everything
  pub blocked: bool,
}

impl StandIn {
  /// A user in `chosen` under `options`, in whatever order and however often each is named.
  ///
  /// # Errors
  ///
  /// A 400 naming the first of `chosen` that `options` does not have.
  pub fn new(options: &Options, chosen: &[String]) -> Result<Self, ServiceError> {
    let config = &options.transfers.groups;
    if let Some(unknown) = chosen.iter().find(|name| {
      !BUILTIN_GROUPS.contains(&name.as_str()) && !config.user_defined.contains_key(*name)
    }) {
      return Err(ServiceError::invalid(
        "Unknown group",
        format!("The configuration has no group '{unknown}'"),
      ));
    }
    let chosen: BTreeSet<&str> = chosen.iter().map(String::as_str).collect();
    let country = config
      .ordered()
      .into_iter()
      .filter(|name| chosen.contains(name))
      .find_map(|name| config.user_defined.get(name)?.countries.first())
      // a file may write it either way, and the country database in capitals
      .map(|code| code.to_ascii_uppercase());
    // the groups go in as chosen rather than by country, which would leave out a chosen group of
    // another country and add one of the same that was not chosen
    let groups = chosen
      .iter()
      .filter(|name| ![DEFAULT_GROUP, BLACKLISTED_GROUP].contains(name))
      .map(|name| groups::describe(options, name))
      .collect();
    Ok(Self {
      placement: groups::place_in(options, groups, chosen.contains(PRIVILEGED_GROUP)),
      country,
      blocked: chosen.contains(BLACKLISTED_GROUP),
    })
  }
}
