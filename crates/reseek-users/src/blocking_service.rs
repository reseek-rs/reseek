//! Blocked users.

use api_types::auth::Principal;
use api_types::users::blocking::{Block, BlockImportResult, BlockRequest, BlockedUsers};
use async_trait::async_trait;

use reseek_core::error::ServiceError;

const DOMAIN: &str = "blocking";

/// The users to block, as an import gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockImport {
  /// usernames, each blocked with the default scopes
  Names(Vec<String>),
  /// whole blocks, as an export wrote them
  Blocks(Vec<Block>),
}

/// What an import did.
#[derive(Clone, Debug, Default)]
pub struct Imported {
  /// how many entries made a block and how many did not
  pub counts: BlockImportResult,
  /// the blocks it made
  pub blocks: Vec<Block>,
}

/// Blocking and unblocking users, and the lists of who is blocked.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait BlockingService: Send + Sync {
  /// The blocked users, with those the configuration blocks when asked for, and the
  /// configuration's blocking rules.
  async fn blocked(&self, include_config: bool) -> Result<BlockedUsers, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Blocks a user, or replaces their block, as `by`. `request` has passed the API's checks,
  /// and its `expiresIn` is read as `expires_in`. Blocking ourselves, or with no scopes given
  /// and none configured, is a conflict.
  async fn block(
    &self,
    by: &Principal,
    username: &str,
    request: BlockRequest,
    expires_in: Option<std::time::Duration>,
  ) -> Result<Block, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Removes a user's block as `by`; 404 when they are not blocked, a conflict when the
  /// configuration blocks them.
  async fn unblock(&self, by: &Principal, username: &str) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Blocks every user of `import` not blocked yet, as `by`; an expired block, one naming no
  /// scope and one whose reason is too long are skipped.
  async fn import(&self, by: &Principal, import: BlockImport) -> Result<Imported, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Every block made through the API, for an export.
  async fn export(&self) -> Result<Vec<Block>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
