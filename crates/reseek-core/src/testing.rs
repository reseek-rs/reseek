//! What a test of an engine outside the daemon is handed: a state document of its own, and the
//! committed API contract.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use reseek_config::testing::temp_config;
use tokio_util::sync::CancellationToken;

use crate::live::Live;
use crate::state::StateOwner;

/// A state document of its own, for a daemon with the default options, for an engine tested
/// without the rest of the daemon. The directories it names are gone: a test that needs them
/// makes the state from its own configuration.
pub fn state() -> StateOwner {
  let config = temp_config("");
  StateOwner::new(
    &config.config.current(),
    &config.paths,
    Live::new(CancellationToken::new()),
  )
}

/// The names of a schema's values in the committed API contract.
pub fn contract_values(schema: &str) -> Vec<String> {
  let contract: serde_json::Value =
    serde_json::from_str(include_str!("../../../api/openapi.json")).unwrap();
  contract["components"]["schemas"][schema]["enum"]
    .as_array()
    .unwrap_or_else(|| panic!("{schema} has values in the contract"))
    .iter()
    .map(|value| value.as_str().unwrap().to_string())
    .collect()
}
