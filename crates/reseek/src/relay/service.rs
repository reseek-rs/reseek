//! The relay API's calls, answered by the controller. The routes check that the daemon started
//! with relay mode on first, so a call only reaches a controller that runs.

use api_types::relay::{RelayAgentState, RelayFileUploadResult};
use async_trait::async_trait;
use axum::extract::Multipart;
use axum::response::Response;
use uuid::Uuid;

use super::{Controller, Relay};
use crate::error::ServiceError;
use crate::services::{AgentCredential, RelayService};

impl Relay {
  /// The controller, which runs once the daemon started with relay mode on, as the relay routes
  /// check before they call it.
  pub fn controller(&self) -> &std::sync::Arc<Controller> {
    self
      .controller
      .as_ref()
      .expect("the relay routes answer only with relay mode on")
  }
}

#[async_trait]
impl RelayService for Relay {
  async fn agents(&self) -> Result<Vec<RelayAgentState>, ServiceError> {
    Ok(self.controller().agents())
  }

  async fn kick(&self, name: &str) -> Result<(), ServiceError> {
    if self.controller().kick(name) {
      Ok(())
    } else {
      Err(ServiceError::not_found(format!(
        "Agent {name} is not connected"
      )))
    }
  }

  async fn receive_shares(
    &self,
    token: Uuid,
    agent: AgentCredential,
    form: Multipart,
  ) -> Result<(), ServiceError> {
    self.controller().receive_shares(token, agent, form).await
  }

  async fn receive_file(
    &self,
    token: Uuid,
    agent: AgentCredential,
    form: Multipart,
  ) -> Result<RelayFileUploadResult, ServiceError> {
    self.controller().receive_file(token, agent, form).await
  }

  async fn serve_download(
    &self,
    token: Uuid,
    agent: AgentCredential,
    filename: String,
  ) -> Result<Response, ServiceError> {
    self
      .controller()
      .serve_download(token, agent, filename)
      .await
  }
}
