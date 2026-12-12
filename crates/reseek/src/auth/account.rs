//! What the daemon keeps about accounts: the authentication database, the cookie key, the failure
//! limits, the local accounts and the OpenID Connect providers.

use crate::db::{Database, DbError, Location};

use super::limits::Limits;
use super::local::Accounts;
use super::secret::Secret;
use super::{oidc, passwords, store};

/// The prefix of an API token.
pub const TOKEN_PREFIX: &str = "slsk_";

/// What the daemon keeps to tell who a request is: the authentication database, the key its
/// cookies are made with, the failure limits and the local accounts.
pub struct Auth {
  /// `auth.db`
  pub db: Database,
  /// the key session cookies and sealed state are made with
  pub secret: Secret,
  /// failed attempts by address
  pub limits: Limits,
  /// the local accounts with their password hashes
  pub accounts: Accounts,
  /// the OpenID Connect providers in use
  pub oidc: oidc::Providers,
  /// the turn for the configuration changes browser sessions make, so the one that sets a
  /// password is recorded before the options are taken to stand
  pub setters: passwords::Setters,
}

impl Auth {
  /// Opens `auth.db` in `location` and loads the cookie key from it.
  pub async fn open(location: &Location) -> Result<Self, DbError> {
    let db = Database::open(&store::SCHEMA, location).await?;
    let secret = Secret::load(&db).await?;
    Ok(Self {
      db,
      secret,
      limits: Limits::default(),
      accounts: Accounts::default(),
      oidc: oidc::Providers::default(),
      setters: passwords::Setters::default(),
    })
  }
}
