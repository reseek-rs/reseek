//! A configuration for the tests that boot no daemon, here and in the crates above.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

use cascade::Watcher;

use crate::Options;
use crate::load::{self, ConfigFiles, Sources};
use crate::paths::{Defaults, Paths};

/// A configuration loaded from a temporary directory, with the directories it names.
pub struct TempConfig {
  /// its options, read again from `dir` on each reload
  pub config: Watcher<Options>,
  /// every path of the options it started with, created
  pub paths: Paths,
  /// the directory holding `config.toml` and every directory of `paths`
  pub dir: tempfile::TempDir,
}

/// The options of a configuration whose `config.toml` holds `config`, laid over the defaults as
/// the daemon lays them.
pub fn options(config: &str) -> Options {
  temp_config(config).config.current().values.clone()
}

/// A configuration whose `config.toml` holds `config`, loaded with no environment, command line
/// or overrides file, with its directories created as the daemon creates them at startup.
pub fn temp_config(config: &str) -> TempConfig {
  let dir = tempfile::tempdir().unwrap();
  std::fs::write(dir.path().join("config.toml"), config).unwrap();
  let defaults = Defaults::new(Some(dir.path()));
  let sources = Sources {
    env: Vec::new(),
    files: ConfigFiles::new(&[], dir.path()).unwrap(),
    cli: Vec::new(),
  };
  let config = Watcher::new(load::layers(&sources, &defaults, None)).unwrap();
  let paths = defaults.resolve(&config.current().values).unwrap();
  paths.create().unwrap();
  TempConfig { config, paths, dir }
}
