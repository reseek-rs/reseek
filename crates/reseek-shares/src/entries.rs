//! Which directory entries are kept out of what reseek shares and serves: hidden entries, which
//! Unix marks with a leading dot in the name and Windows with an attribute, and the entries
//! Windows marks as the system's own.

use std::ffi::OsStr;

#[cfg(windows)]
const HIDDEN: u32 = 0x2;
#[cfg(windows)]
const SYSTEM: u32 = 0x4;

/// An entry's metadata as far as it says hidden and system, which only Windows keeps there. The
/// standard library's metadata and the directory walk's both give it.
pub trait Marked {
  /// The attributes Windows keeps of the entry.
  #[cfg(windows)]
  fn attributes(&self) -> u32;
}

impl Marked for std::fs::Metadata {
  #[cfg(windows)]
  fn attributes(&self) -> u32 {
    use std::os::windows::fs::MetadataExt;
    self.file_attributes()
  }
}

impl Marked for walkdir::Metadata {
  #[cfg(windows)]
  fn attributes(&self) -> u32 {
    use walkdir::os::windows::MetadataExt;
    self.file_attributes()
  }
}

/// Whether the entry named `name` is hidden. Windows keeps this in `metadata`, so there an
/// entry whose metadata was not read is not hidden.
#[cfg(not(windows))]
pub fn hidden(name: &OsStr, _metadata: Option<&impl Marked>) -> bool {
  name.as_encoded_bytes().starts_with(b".")
}

/// Whether the entry named `name` is hidden. Windows keeps this in `metadata`, so there an
/// entry whose metadata was not read is not hidden.
#[cfg(windows)]
pub fn hidden(_name: &OsStr, metadata: Option<&impl Marked>) -> bool {
  metadata.is_some_and(|m| m.attributes() & HIDDEN != 0)
}

/// Whether Windows marks the entry as the system's own; no entry is elsewhere.
#[cfg(windows)]
pub fn system(metadata: &impl Marked) -> bool {
  metadata.attributes() & SYSTEM != 0
}

/// Whether Windows marks the entry as the system's own; no entry is elsewhere.
#[cfg(not(windows))]
pub fn system(_metadata: &impl Marked) -> bool {
  false
}

/// Whether the entry is hidden or the system's own: the entries shares, archives, pruning and
/// the log file list leave out.
pub fn left_out(name: &OsStr, metadata: Option<&impl Marked>) -> bool {
  hidden(name, metadata) || metadata.is_some_and(system)
}
