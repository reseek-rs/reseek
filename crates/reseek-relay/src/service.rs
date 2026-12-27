//! The relay API's calls: the controller's agents and their uploads, answered by the
//! controller. The routes check that the daemon started with relay mode on first, so a call only
//! reaches a controller that runs.

use std::sync::Arc;

use api_types::relay::{RelayAgentState, RelayFileUploadResult};
use async_trait::async_trait;
use http::Response;
use reseek_core::body::Streamed;
use reseek_core::error::ServiceError;
use uuid::Uuid;

use crate::{Controller, Form, Relay};

const DOMAIN: &str = "relay";

/// Who an agent's request says it is: its instance name and the credential it made for the
/// request's token, with the address the request came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentCredential {
  /// the agent's instance name, from `X-Relay-Agent`
  pub agent: String,
  /// the credential for the token, from `X-Relay-Credential`
  pub credential: String,
  /// the address the request came from
  pub address: std::net::IpAddr,
}

/// The agents connected to this controller with what they send it. An unknown or unregistered
/// agent, and a credential that does not check out, is a 401.
#[async_trait]
// the default bodies answer 503 without looking at their arguments
#[allow(unused_variables)]
pub trait RelayService: Send + Sync {
  /// The agents that logged in to this controller.
  async fn agents(&self) -> Result<Vec<RelayAgentState>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Closes an agent's connection and unloads its shares; 404 when it is not connected.
  async fn kick(&self, name: &str) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes an agent's share list and share database for the upload asked for with `token`.
  async fn receive_shares(
    &self,
    token: Uuid,
    agent: AgentCredential,
    form: Form,
  ) -> Result<(), ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// Takes the file an agent sends for the upload asked for with `token`, passes it on to the
  /// peer, and answers once that upload has ended.
  async fn receive_file(
    &self,
    token: Uuid,
    agent: AgentCredential,
    form: Form,
  ) -> Result<RelayFileUploadResult, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }

  /// A finished download an agent fetches with `token`, by its path relative to the downloads
  /// directory, as the whole response.
  async fn serve_download(
    &self,
    token: Uuid,
    agent: AgentCredential,
    filename: String,
  ) -> Result<Response<Streamed>, ServiceError> {
    Err(ServiceError::not_implemented(DOMAIN))
  }
}

impl Relay {
  /// The controller, which runs once the daemon started with relay mode on; [`disabled`]
  /// without it.
  pub fn controller(&self) -> Result<&Arc<Controller>, ServiceError> {
    self.controller.as_ref().ok_or_else(disabled)
  }
}

/// What every relay call answers on a daemon that did not start with relay mode on.
pub fn disabled() -> ServiceError {
  ServiceError::disabled("relay_disabled", "Relay mode is disabled on this instance")
}

#[async_trait]
impl RelayService for Relay {
  async fn agents(&self) -> Result<Vec<RelayAgentState>, ServiceError> {
    Ok(self.controller()?.agents())
  }

  async fn kick(&self, name: &str) -> Result<(), ServiceError> {
    if self.controller()?.kick(name) {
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
    form: Form,
  ) -> Result<(), ServiceError> {
    self.controller()?.receive_shares(token, agent, form).await
  }

  async fn receive_file(
    &self,
    token: Uuid,
    agent: AgentCredential,
    form: Form,
  ) -> Result<RelayFileUploadResult, ServiceError> {
    self.controller()?.receive_file(token, agent, form).await
  }

  async fn serve_download(
    &self,
    token: Uuid,
    agent: AgentCredential,
    filename: String,
  ) -> Result<Response<Streamed>, ServiceError> {
    self
      .controller()?
      .serve_download(token, agent, filename)
      .await
  }
}
