//! The identity a trusted reverse proxy forwarded, which a session it signs in records.

use api_types::auth::Role;

use super::roles::Mapping;
use crate::config::Proxy;

/// The identity a proxy forwarded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Forwarded {
  /// the username
  pub username: String,
  /// the user's groups
  pub groups: Vec<String>,
  /// the user's email address
  pub email: Option<String>,
}

impl Forwarded {
  /// The subject its requests act as.
  pub fn subject(&self) -> String {
    format!("proxy:{}", self.username)
  }

  /// The role its groups give, `None` when it is refused.
  pub fn role(&self, proxy: &Proxy) -> Option<Role> {
    Mapping::from(&proxy.role_mapping).role(&self.groups)
  }
}
