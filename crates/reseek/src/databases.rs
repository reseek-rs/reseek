//! The database files as the Data tab shows them: their sizes on disk, and rebuilding one
//! without its free pages.

use std::path::Path;

use api_types::application::DatabaseFile;
use tracing::{debug, warn};

use crate::db::Database;
use reseek_core::error::ServiceError;

/// Every database the daemon opened.
pub struct Databases {
  list: Vec<Database>,
}

impl Databases {
  /// The databases of `list`; those in memory are left out of the listing.
  pub fn new(list: Vec<Database>) -> Self {
    Self { list }
  }

  /// Lets SQLite update its statistics in every database before the daemon stops.
  pub async fn close(&self) {
    for db in &self.list {
      db.close().await;
    }
  }

  /// The database whose file is `<name>.db`.
  fn named(&self, name: &str) -> Option<&Database> {
    self
      .list
      .iter()
      .find(|db| db.path().and_then(stem).as_deref() == Some(name))
  }
}

/// A database file's name without `.db`.
fn stem(path: &Path) -> Option<String> {
  path
    .file_name()?
    .to_str()?
    .strip_suffix(".db")
    .map(str::to_string)
}

/// The size of the file at `path`, 0 when there is none or it cannot be read.
async fn size(path: &Path) -> u64 {
  match tokio::fs::metadata(path).await {
    Ok(metadata) => metadata.len(),
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
    Err(e) => {
      warn!(file = %path.display(), error = %e, "database file size not read");
      0
    }
  }
}

impl Databases {
  /// The database files with their sizes on disk; none while the databases are in memory.
  pub async fn databases(&self) -> Vec<DatabaseFile> {
    let mut files = Vec::new();
    for path in self.list.iter().filter_map(Database::path) {
      let Some(name) = stem(path) else {
        continue;
      };
      let mut wal = path.as_os_str().to_owned();
      wal.push("-wal");
      files.push(DatabaseFile {
        name,
        path: path.display().to_string(),
        size_bytes: size(path).await,
        wal_size_bytes: size(Path::new(&wal)).await,
      });
    }
    files
  }

  /// The names of the database files, as the Data tab lists them.
  pub fn names(&self) -> Vec<String> {
    self
      .list
      .iter()
      .filter_map(|db| db.path().and_then(stem))
      .collect()
  }

  /// Rebuilds the database file `name` without its free pages; returns how many bytes the
  /// file and its write-ahead log shrank by. 404 for a name no file has.
  pub async fn vacuum(&self, name: &str) -> Result<u64, ServiceError> {
    let db = self
      .named(name)
      .ok_or_else(|| ServiceError::not_found(format!("No database named {name}")))?;
    let before = on_disk(db).await;
    db.vacuum().await.map_err(|e| {
      warn!(database = name, error = %e, "database not vacuumed");
      ServiceError::internal(e).logged()
    })?;
    let freed = before.saturating_sub(on_disk(db).await);
    debug!(database = name, freed, "database vacuumed");
    Ok(freed)
  }
}

/// The size of `db`'s file and its write-ahead log.
async fn on_disk(db: &Database) -> u64 {
  let Some(path) = db.path() else {
    return 0;
  };
  let mut wal = path.as_os_str().to_owned();
  wal.push("-wal");
  size(path).await + size(Path::new(&wal)).await
}
