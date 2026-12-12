//! What we share: the shares of every host and the scan that indexes them.

use api_types::shares::{Share, ShareFolders, SharesByHost};
use api_types::users::Directory;
use async_trait::async_trait;

use reseek_core::error::ServiceError;

const DOMAIN: &str = "shares";

/// The shares and their scan.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait ShareService: Send + Sync {
  /// The shares of every host, this one listed as `local` even when it has none.
  async fn shares(&self) -> Result<SharesByHost, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The share with the id `id` on any host.
  async fn share(&self, id: &str) -> Result<Share, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Everything every host shares, as the network sees it.
  async fn contents(&self) -> Result<Vec<Directory>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// What the share with the id `id` holds, its own directory included.
  async fn share_contents(&self, id: &str) -> Result<Vec<Directory>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// The folders of this machine a share could be made of, directly in `path` or at the top
  /// without one. Never a file, and nothing a scan would leave out.
  async fn folders(&self, path: Option<String>) -> Result<ShareFolders, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Starts a scan of this host's shares in the background, reading every file again when
  /// `force` is set. A scan already running is a conflict.
  async fn scan(&self, force: bool) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Asks the running scan to stop. No scan running is a conflict.
  async fn cancel_scan(&self) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}
