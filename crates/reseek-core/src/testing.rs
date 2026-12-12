//! What a test of an engine outside the daemon is handed: a state document of its own.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use cascade::Watcher;
use tokio_util::sync::CancellationToken;

use reseek_config::load::{self, ConfigFiles, Sources};
use reseek_config::paths::Defaults;

use crate::live::Live;
use crate::state::StateOwner;

/// A state document of its own, for a daemon with the default options, for an engine tested
/// without the rest of the daemon.
pub fn state() -> StateOwner {
  let dir = tempfile::tempdir().unwrap();
  let defaults = Defaults::new(Some(dir.path()));
  let sources = Sources {
    env: Vec::new(),
    files: ConfigFiles::new(&[], dir.path()).unwrap(),
    cli: Vec::new(),
  };
  let loaded = Watcher::new(load::layers(&sources, &defaults, None))
    .unwrap()
    .current();
  let paths = defaults.resolve(&loaded.values).unwrap();
  StateOwner::new(&loaded, &paths, Live::new(CancellationToken::new()))
}
