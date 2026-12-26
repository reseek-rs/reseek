//! A page of a longer list, and the page sizes the paged lists take.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How many items a page of a paged list holds when the request leaves `limit` out.
pub const LIMIT: u32 = 50;

// each paged query's `#[param(maximum = 500)]` repeats this, since utoipa takes only a literal
/// The most items a page of a paged list holds.
pub const LIMIT_MAX: u32 = 500;

/// Returns [`LIMIT`], the `limit` of a paged query that leaves it out.
pub(crate) fn default_limit() -> u32 {
  LIMIT
}

/// One page of a list, with how many items the whole list has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
  /// the items on this page, in the order asked for
  pub items: Vec<T>,
  /// how many items match, on every page together
  pub total: u64,
}
