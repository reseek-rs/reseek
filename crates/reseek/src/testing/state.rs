//! A state document for an engine tested without the rest of the daemon.

use cascade::Watcher;
use tokio_util::sync::CancellationToken;

use crate::config::load::{self, ConfigFiles, Sources};
use crate::live::Live;
use crate::paths::Defaults;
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
