//! Where the country of a user's address comes from.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The database that gives the country of a user's address, the reply of
/// `GET /users/country-database`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CountryDatabase {
  /// where `users.country_database` takes it from
  pub source: CountrySource,
  /// when it was last downloaded, or read when it is a file; null while it is off or not loaded
  pub refreshed_at: Option<DateTime<Utc>>,
}

/// Where the country database comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CountrySource {
  /// nowhere, so no country is told from an address
  Off,
  /// DB-IP Lite, the default, whose license asks for a link to DB-IP where its data is shown
  DbIpLite,
  /// another URL
  Url,
  /// a file
  File,
}
