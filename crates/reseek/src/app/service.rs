//! The application service: connecting to the Soulseek server and disconnecting from it, the
//! release check asked for now, and the database files.

use std::sync::Arc;

use api_types::application::DatabaseFile;
use api_types::state::VersionInfo;
use async_trait::async_trait;
use tracing::{info, warn};

use crate::databases::Databases;
use crate::services::ApplicationService;
use reseek_core::error::ServiceError;
use reseek_core::state::StateOwner;
use reseek_core::version::Releases;
use reseek_network::Connected;
use reseek_network::Network;

/// The application service over the network, the release feed and the databases.
pub struct Application {
  /// the client and its watchdog
  pub network: Arc<Network>,
  /// the release feed
  pub releases: Arc<Releases>,
  /// where the release check's outcome goes
  pub state: StateOwner,
  /// the database files
  pub databases: Arc<Databases>,
  /// the release feed is never read, as the daemon started with
  pub no_version_check: bool,
}

#[async_trait]
impl ApplicationService for Application {
  async fn connect(&self) -> Result<Connected, ServiceError> {
    Ok(self.network.connect())
  }

  async fn disconnect(&self, reason: Option<String>) -> Result<(), ServiceError> {
    self.network.disconnect(reason).await;
    Ok(())
  }

  async fn check_version(&self) -> Result<VersionInfo, ServiceError> {
    if self.no_version_check {
      info!("Skipping version check; the no-version-check flag is set");
      return Ok(self.state.current().version.clone());
    }
    self.releases.update(&self.state).await.map_err(|e| {
      warn!(error = e, "Failed to check version");
      ServiceError::upstream("Could not check the version", Some(e))
    })
  }

  async fn databases(&self) -> Result<Vec<DatabaseFile>, ServiceError> {
    Ok(self.databases.databases().await)
  }
}
