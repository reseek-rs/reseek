//! Where reseek keeps its files: the four base directories, what lives in each, creating them,
//! and the lock that keeps a second instance off the same data.
//!
//! The defaults come from the platform's conventional places (the `directories` crate), or from
//! one tree under the application directory when `--app-dir` is given. A `paths.*` or
//! `directories.*` option overrides either. Downloads go under the data directory, except on
//! Windows, where finished ones go to a `reseek` folder in the user's Downloads folder.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};

use directories::{ProjectDirs, UserDirs};

use crate::config::Options;
use crate::db::Location;
use crate::safety::Os;

/// The four base directories and the downloads folder before the options are read.
#[derive(Clone, Debug)]
pub struct Defaults {
  config: Option<PathBuf>,
  data: Option<PathBuf>,
  cache: Option<PathBuf>,
  logs: Option<PathBuf>,
  /// where finished downloads go when not under the data directory
  downloads: Option<PathBuf>,
}

/// Every place reseek reads or writes, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct Paths {
  /// the configuration directory
  pub config: PathBuf,
  /// the data directory
  pub data: PathBuf,
  /// the cache directory
  pub cache: PathBuf,
  /// the log directory
  pub logs: PathBuf,
  /// where scripts run
  pub scripts: PathBuf,
  /// database backups made before migrations
  pub backups: PathBuf,
  /// finished downloads
  pub downloads: PathBuf,
  /// downloads in progress
  pub incomplete: PathBuf,
  /// whether `downloads` is the default, which is created here rather than required to exist
  pub downloads_is_default: bool,
  /// whether `incomplete` is the default
  pub incomplete_is_default: bool,
}

/// A directory that could not be used, with the message the operator sees.
#[derive(Debug, thiserror::Error)]
#[error("Filesystem exception: {0}")]
pub struct PathError(pub String);

impl Defaults {
  /// The defaults: under `app_dir` when given, else the platform's places for `reseek`.
  pub fn new(app_dir: Option<&Path>) -> Self {
    if let Some(app) = app_dir {
      return Self {
        config: Some(app.to_path_buf()),
        data: Some(app.join("data")),
        cache: Some(app.join("cache")),
        logs: Some(app.join("logs")),
        downloads: None,
      };
    }
    let downloads = user_downloads(Os::CURRENT, || {
      UserDirs::new().and_then(|dirs| dirs.download_dir().map(Path::to_path_buf))
    });
    match ProjectDirs::from("", "", "reseek") {
      Some(dirs) => Self {
        config: Some(dirs.config_dir().to_path_buf()),
        data: Some(dirs.data_local_dir().to_path_buf()),
        cache: Some(dirs.cache_dir().to_path_buf()),
        // only some platforms have a state directory; the others keep logs with the data
        logs: Some(
          dirs
            .state_dir()
            .unwrap_or_else(|| dirs.data_local_dir())
            .join("logs"),
        ),
        downloads,
      },
      None => Self {
        config: None,
        data: None,
        cache: None,
        logs: None,
        downloads,
      },
    }
  }

  /// The default data directory, `None` when there is no home directory to put it in.
  pub fn data(&self) -> Option<&Path> {
    self.data.as_deref()
  }

  /// The default downloads and incomplete directories with the data directory `data`. Downloads
  /// in progress always stay with the data.
  pub fn downloads(&self, data: &Path) -> (PathBuf, PathBuf) {
    let downloads = self
      .downloads
      .clone()
      .unwrap_or_else(|| data.join("downloads"));
    (downloads, data.join("incomplete"))
  }

  /// The configuration directory: `configured` (from `RESEEK_CONFIG_DIR` or `--config-dir`)
  /// when given, else the default.
  pub fn config_dir(&self, configured: Option<PathBuf>) -> Result<PathBuf, PathError> {
    configured
      .or_else(|| self.config.clone())
      .ok_or_else(|| no_home("paths.config"))
  }

  /// Every path for `options`.
  pub fn resolve(&self, options: &Options) -> Result<Paths, PathError> {
    let pick = |set: &Option<PathBuf>, default: &Option<PathBuf>, key: &str| {
      set
        .clone()
        .or_else(|| default.clone())
        .ok_or_else(|| no_home(key))
    };
    let config = pick(&options.paths.config, &self.config, "paths.config")?;
    let data = pick(&options.paths.data, &self.data, "paths.data")?;
    let cache = pick(&options.paths.cache, &self.cache, "paths.cache")?;
    let logs = pick(&options.paths.logs, &self.logs, "paths.logs")?;
    let (downloads, incomplete) = self.downloads(&data);
    let dirs = &options.directories;
    Ok(Paths {
      scripts: config.join("scripts"),
      backups: data.join("backups"),
      downloads_is_default: dirs.downloads.is_none(),
      incomplete_is_default: dirs.incomplete.is_none(),
      downloads: dirs.downloads.clone().unwrap_or(downloads),
      incomplete: dirs.incomplete.clone().unwrap_or(incomplete),
      config,
      data,
      cache,
      logs,
    })
  }
}

/// The `reseek` folder in the user's Downloads folder on `os`, which `find` gives, when
/// finished downloads go there: on Windows, where reseek runs as the user. A folder of its own
/// keeps the retention of finished downloads and sharing them to reseek's files. Elsewhere
/// reseek usually runs as a service, whose downloads stay with its data.
fn user_downloads(os: Os, find: impl FnOnce() -> Option<PathBuf>) -> Option<PathBuf> {
  match os {
    Os::Windows => find().map(|downloads| downloads.join("reseek")),
    Os::Unix => None,
  }
}

fn no_home(key: &str) -> PathError {
  PathError(format!(
    "no home directory to keep {key} in; give --app-dir or RESEEK_APP_DIR, or set the paths.* \
     options"
  ))
}

impl Paths {
  /// Where the databases are opened: in the data directory, or in memory with
  /// `flags.volatile`.
  pub fn databases(&self, options: &Options) -> Location {
    Location {
      data: self.data.clone(),
      backups: self.backups.clone(),
      volatile: options.flags.volatile,
      log_sql: options.flags.log_sql,
    }
  }

  /// The file the runtime overrides are kept in.
  pub fn overrides(&self) -> PathBuf {
    self.data.join("overrides.toml")
  }

  /// The instance lock.
  pub fn lock(&self) -> PathBuf {
    self.data.join("reseek.lock")
  }

  /// Creates every directory reseek owns and checks it can write where it must. The download
  /// directories are only created when they are the defaults; a configured one must exist.
  pub fn create(&self) -> Result<(), PathError> {
    create(&self.config)?;
    // the configuration directory may be read-only, such as a Nix store path, so scripts/ is
    // made only where it can be; a script run without it fails with its own error
    let _ = std::fs::create_dir_all(&self.scripts);
    for dir in [&self.data, &self.cache, &self.logs] {
      create(dir)?;
      writable(dir)?;
    }
    create_private(&self.backups)?;
    writable(&self.backups)?;
    for (dir, default) in [
      (&self.downloads, self.downloads_is_default),
      (&self.incomplete, self.incomplete_is_default),
    ] {
      if default {
        create(dir)?;
        writable(dir)?;
      }
    }
    Ok(())
  }
}

/// The folder under the analysis directory that holds files uploaded for one analysis.
pub const UPLOADS_FOLDER: &str = "uploads";

/// Where files uploaded for one analysis are held under the data directory `data`.
pub fn uploads_dir(data: &Path) -> PathBuf {
  data.join("analysis").join(UPLOADS_FOLDER)
}

fn create(dir: &Path) -> Result<(), PathError> {
  std::fs::create_dir_all(dir).map_err(|e| not_created(dir, e))
}

/// Creates `dir` accessible by its owner only, its missing parents as [`create`] does. The
/// backups of private databases hold credentials.
fn create_private(dir: &Path) -> Result<(), PathError> {
  if let Some(parent) = dir.parent() {
    create(parent)?;
  }
  let mut builder = std::fs::DirBuilder::new();
  builder.recursive(true);
  #[cfg(unix)]
  std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
  builder.create(dir).map_err(|e| not_created(dir, e))
}

fn not_created(dir: &Path, e: std::io::Error) -> PathError {
  PathError(format!(
    "Directory {} does not exist, and could not be created: {e}",
    dir.display()
  ))
}

/// Checks `dir` is writable by creating and removing a file with a fresh name.
pub fn probe(dir: &Path) -> std::io::Result<()> {
  let probe = dir.join(uuid::Uuid::new_v4().to_string());
  File::create(&probe)?;
  std::fs::remove_file(&probe)
}

/// [`probe`] with the message of a directory reseek owns.
fn writable(dir: &Path) -> Result<(), PathError> {
  probe(dir).map_err(|e| PathError(format!("Directory {} is not writeable: {e}", dir.display())))
}

/// The lock that keeps a second instance off the same data directory; released when dropped
/// or when the process ends.
#[derive(Debug)]
pub struct InstanceLock {
  _file: File,
}

/// Why the instance lock was not taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
  /// another process holds it
  #[error("An instance of reseek is already running (lock held on {})", .0.display())]
  Held(PathBuf),
  /// the lock file could not be opened or locked
  #[error("could not take the instance lock {}: {source}", path.display())]
  Io {
    /// the lock file
    path: PathBuf,
    /// why
    source: std::io::Error,
  },
}

impl InstanceLock {
  /// Takes the lock at `path`, without waiting.
  pub fn acquire(path: &Path) -> Result<Self, LockError> {
    let io = |source| LockError::Io {
      path: path.to_path_buf(),
      source,
    };
    let file = File::options()
      .create(true)
      .truncate(false)
      .write(true)
      .open(path)
      .map_err(io)?;
    match file.try_lock() {
      Ok(()) => Ok(Self { _file: file }),
      Err(TryLockError::WouldBlock) => Err(LockError::Held(path.to_path_buf())),
      Err(TryLockError::Error(e)) => Err(io(e)),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[cfg(unix)]
  #[test]
  fn the_backups_directory_is_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("data/backups");
    create_private(&backups).unwrap();
    let mode = std::fs::metadata(&backups).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
  }

  #[cfg(unix)]
  #[test]
  fn a_read_only_configuration_directory_needs_no_scripts_directory() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config");
    std::fs::create_dir(&config).unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o555)).unwrap();
    let mut paths = Defaults::new(Some(dir.path()))
      .resolve(&Options::default())
      .unwrap();
    paths.scripts = config.join("scripts");
    paths.config = config;
    paths.create().unwrap();
    assert!(!paths.scripts.exists());
  }

  #[test]
  fn the_app_dir_puts_everything_under_one_root_and_options_override() {
    let defaults = Defaults::new(Some(Path::new("/app")));
    let mut options = Options::default();
    let paths = defaults.resolve(&options).unwrap();
    assert_eq!(paths.config, Path::new("/app"));
    assert_eq!(paths.data, Path::new("/app/data"));
    assert_eq!(paths.cache, Path::new("/app/cache"));
    assert_eq!(paths.logs, Path::new("/app/logs"));
    assert_eq!(paths.downloads, Path::new("/app/data/downloads"));
    assert_eq!(paths.scripts, Path::new("/app/scripts"));
    assert!(paths.downloads_is_default);

    options.paths.data = Some("/var/lib/reseek".into());
    options.directories.incomplete = Some("/scratch".into());
    let paths = defaults.resolve(&options).unwrap();
    assert_eq!(paths.downloads, Path::new("/var/lib/reseek/downloads"));
    assert_eq!(paths.incomplete, Path::new("/scratch"));
    assert!(!paths.incomplete_is_default);
    assert_eq!(paths.lock(), Path::new("/var/lib/reseek/reseek.lock"));
  }

  #[test]
  fn finished_downloads_go_to_a_reseek_folder_in_downloads_on_windows_only() {
    let downloads = PathBuf::from(r"C:\Users\alice\Downloads");
    let folder = downloads.join("reseek");
    assert_eq!(
      user_downloads(Os::Windows, || Some(downloads)),
      Some(folder.clone())
    );
    assert_eq!(user_downloads(Os::Windows, || None), None);
    assert_eq!(
      user_downloads(Os::Unix, || panic!("not looked up off Windows")),
      None
    );

    let defaults = Defaults {
      downloads: Some(folder.clone()),
      ..Defaults::new(Some(Path::new("/app")))
    };
    let mut options = Options::default();
    let paths = defaults.resolve(&options).unwrap();
    assert_eq!(paths.downloads, folder);
    assert!(paths.downloads_is_default);
    assert_eq!(paths.incomplete, Path::new("/app/data/incomplete"));
    options.directories.downloads = Some("/music".into());
    assert_eq!(
      defaults.resolve(&options).unwrap().downloads,
      Path::new("/music")
    );
  }

  #[test]
  fn a_second_lock_on_the_same_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("reseek.lock");
    let first = InstanceLock::acquire(&path).unwrap();
    assert!(matches!(
      InstanceLock::acquire(&path),
      Err(LockError::Held(_))
    ));
    drop(first);
    InstanceLock::acquire(&path).unwrap();
  }
}
