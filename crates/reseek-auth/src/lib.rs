//! The accounts of reseek: who may sign in and how. The local accounts and their passwords,
//! browser sessions, API tokens and configuration API keys, OpenID Connect providers, the roles
//! each way in gives, the limits on failed attempts, and the key cookies are made with.
//!
//! Reading a credential off a request, and enforcing what it allows, is the daemon's.

#![warn(missing_docs)]

pub mod caller;
pub mod forwarded;
pub mod keys;
pub mod limits;
pub mod local;
pub mod networks;
pub mod oidc;
pub mod passwords;
pub mod roles;
pub mod secret;
pub mod sessions;
pub mod store;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod tokens;

use reseek_shares::db::{Database, DbError, Location};

use limits::Limits;
use local::Accounts;
use secret::Secret;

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
