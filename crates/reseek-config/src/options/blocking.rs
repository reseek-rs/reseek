//! Who is refused, from what, and what they are told.

use std::path::PathBuf;

use cascade::Cascade;
use serde::{Deserialize, Serialize};

use super::NOT_SHARED;

/// User blocking. The users, patterns, networks, countries and blocklist file here block from
/// everything, whatever groups a user is in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Blocking {
  /// Usernames blocked from everything.
  pub users: Vec<String>,
  /// Regular expressions matched against usernames.
  pub patterns: Vec<String>,
  /// Networks whose users are blocked. Their private messages are also dropped and their room
  /// messages hidden, once their address is known.
  pub networks: Vec<String>,
  /// Two-letter codes of the countries whose users are blocked, such as `SE`. The country is that
  /// of the user's address in `users.country_database`, and no country is blocked while that is off
  /// or does not know the address.
  pub countries: Vec<String>,
  /// Reason a download is refused for a block, unless a group of the user's that blocks from
  /// uploads sets its own. Variables such as
  /// `{{user}}`, the name of the user asking, are replaced with their values. Empty for the
  /// built-in reason.
  pub refusal_reason: String,
  /// Blocklist file.
  pub blocklist: Blocklist,
  /// What a new block covers unless it says otherwise. Any of `uploads`, `searches`, `browse`,
  /// `messages`, `rooms`, `downloads` and `distributed`.
  #[cascade(env = "RESEEK_BLOCKING_DEFAULT_SCOPES")]
  pub default_scopes: Vec<String>,
}

impl Default for Blocking {
  fn default() -> Self {
    Self {
      users: Vec::new(),
      patterns: Vec::new(),
      networks: Vec::new(),
      countries: Vec::new(),
      refusal_reason: NOT_SHARED.to_string(),
      blocklist: Blocklist::default(),
      default_scopes: api_types::users::blocking::BlockScope::DEFAULT
        .iter()
        .map(ToString::to_string)
        .collect(),
    }
  }
}

/// Address blocklist.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, Cascade)]
#[serde(default)]
pub struct Blocklist {
  /// Refuses users at the addresses in the blocklist file.
  #[cascade(env = "RESEEK_BLOCKLIST", cli = "--enable-blocklist")]
  pub enabled: bool,
  /// Blocklist file in CIDR, P2P or DAT format, read again when a blocklist setting changes. Listed
  /// users also have their private messages dropped and room messages hidden, once their address is
  /// known. A relative path counts from the file that sets it.
  #[cascade(env = "RESEEK_BLOCKLIST_FILE", cli = "--blocklist-file", path)]
  pub file: Option<PathBuf>,
}
