//! The uploaded pictures of groups, each kept in a file named after its contents while an option
//! names it.

use std::path::{Path, PathBuf};

use cascade::Loaded;
use reseek_config::Options;
use reseek_peers::profile::group_directory;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tracing::{debug, warn};

use super::AppState;

/// Removes the pictures no option names, at the start and after every change of the options, until
/// the daemon stops.
pub(super) async fn follow_changes(app: AppState) {
  let mut changes = app.config.changes();
  loop {
    {
      // an upload keeps its file before it writes the option that names it
      let _writing = app.profile_writes.lock().await;
      remove_unnamed(&app).await;
    }
    tokio::select! {
      () = app.shutdown.cancelled() => return,
      change = changes.recv() => if let Err(RecvError::Closed) = change {
        return;
      },
    }
  }
}

/// Removes each uploaded picture no option names. For a caller holding the profile's writes.
pub(crate) async fn remove_unnamed(app: &AppState) {
  let directory = group_directory(&app.paths.data);
  let kept = match files_in(&directory).await {
    Ok(kept) => kept,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
    Err(e) => {
      return warn!(path = %directory.display(), error = %e, "pictures of groups not listed");
    }
  };
  if kept.is_empty() {
    return;
  }
  let current = app.config.current();
  let texts = match config_texts(&current).await {
    Ok(texts) => texts,
    Err(e) => return warn!(error = %e, "unused pictures of groups not removed"),
  };
  for path in kept {
    if is_named(&current, &texts, &path) {
      continue;
    }
    match tokio::fs::remove_file(&path).await {
      Ok(()) => debug!(path = %path.display(), "unused picture of a group removed"),
      Err(e) => warn!(path = %path.display(), error = %e, "unused picture of a group not removed"),
    }
  }
}

async fn files_in(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
  let mut entries = tokio::fs::read_dir(directory).await?;
  let mut files = Vec::new();
  while let Some(entry) = entries.next_entry().await? {
    if entry.file_type().await?.is_file() {
      files.push(entry.path());
    }
  }
  Ok(files)
}

/// The text of each configuration file.
async fn config_texts(current: &Loaded<Options>) -> std::io::Result<Vec<String>> {
  let mut texts = Vec::new();
  for file in &current.files {
    match tokio::fs::read_to_string(&file.path).await {
      Ok(text) => texts.push(text),
      Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
      Err(e) => return Err(e),
    }
  }
  Ok(texts)
}

/// Whether an option names the picture at `path`: in effect, under a runtime override, or in the
/// configuration files `texts`, whose value counts again once the one over it is gone. Told by the
/// file's name, which comes from its contents, so a path written another way still counts.
fn is_named(current: &Loaded<Options>, texts: &[String], path: &Path) -> bool {
  // the names are made here, of hexadecimal digits
  let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
    return false;
  };
  let below = current.overrides.values().map(|under| &under.declared);
  std::iter::once(current.tree())
    .chain(below)
    .any(|value| holds(value, name))
    || texts.iter().any(|text| text.contains(name))
}

/// Whether one of the strings in `value` is a path to a file named `name`.
fn holds(value: &Value, name: &str) -> bool {
  match value {
    Value::String(text) => Path::new(text).file_name().is_some_and(|file| file == name),
    Value::Array(items) => items.iter().any(|item| holds(item, name)),
    Value::Object(fields) => fields.values().any(|field| holds(field, name)),
    Value::Null | Value::Bool(_) | Value::Number(_) => false,
  }
}
