//! Layered configuration that remembers where each value came from.
//!
//! A configuration is a struct deriving [`Cascade`]. Its values come from layers, each
//! replacing the one before per key: the defaults (`T::default()`), environment variables, TOML
//! files, the command line, and runtime overrides. A list or a map whose keys the user picks is
//! one value, replaced whole by the highest layer that sets it, except that a file's map is laid
//! over the entries the map holds by default, that a runtime override of a map keeps its entries
//! over the files entry by entry, and that one of an order keeps its order over the names the
//! files add or remove. [`Layers`] loads a [`Loaded`]: the values, the [`Source`] of each, and
//! warnings for keys nothing knows.
//!
//! A [`Watcher`] reloads when the files change or when asked, keeps the last good values when
//! a reload fails, and reports what changed grouped by when it takes effect ([`Apply`]). It
//! also sets and removes runtime overrides ([`Override`]), which end with the process, and
//! writes the files with [`FileEditor`] so their comments are kept. [`ConfigView`] is all of it in one serializable document.
//!
//! ```
//! use std::collections::BTreeMap;
//! use cascade::{Cascade, Layers};
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Clone, Default, Serialize, Deserialize, Cascade)]
//! #[cascade(env_alias_prefix(from = "APP_", to = "NEW_"))]
//! #[serde(default)]
//! struct Options {
//!   /// Logs more.
//!   #[cascade(env = "APP_DEBUG", cli = "-d|--debug", apply = "restart")]
//!   debug: bool,
//!   server: Server,
//!   /// Keys that may use the API, by name.
//!   #[cascade(user_keyed)]
//!   api_keys: BTreeMap<String, ApiKey>,
//! }
//!
//! #[derive(Clone, Default, Serialize, Deserialize, Cascade)]
//! #[serde(default)]
//! struct Server {
//!   /// The password to log in with.
//!   #[cascade(env = "APP_PASSWORD", apply = "reconnect", secret)]
//!   password: Option<String>,
//!   /// Read buffer size.
//!   #[cascade(env = "APP_BUFFER", kind = "size")]
//!   buffer: u64,
//! }
//!
//! #[derive(Clone, Default, Serialize, Deserialize, Cascade)]
//! struct ApiKey {
//!   #[cascade(secret)]
//!   key: String,
//! }
//!
//! let env = [("NEW_PASSWORD".to_string(), "hunter2".to_string())];
//! let loaded = Layers::<Options>::new().env(env).load().unwrap();
//! assert_eq!(loaded.values.server.password.as_deref(), Some("hunter2"));
//! assert_eq!(loaded.redacted()["server"]["password"], "*****");
//! ```
//!
//! Field attributes, all optional:
//!
//! - `env = "NAME"`: the environment variable that sets the field; `env_alias = "OTHER"`, any
//!   number of times, more names for it. When several are set, the aliases win in the order
//!   given, then `env`. On a struct, `env_alias_prefix(from = "A_", to = "B_")` gives every
//!   field under it named `A_...` the alias `B_...`.
//! - `cli = "--name"` or `cli = "-n|--name"`: the command-line flag that sets the field.
//! - `negated`: the flag turns the boolean off, given alone it sets `false`. Needs `cli`, on a
//!   boolean field.
//! - `apply = "live" | "reconnect" | "restart"`: when a change takes effect, `live` when not
//!   given. On a section it is the default for every field inside.
//! - `secret`: shown as `*****`, never logged. On a section, every field inside.
//! - `path`: a filesystem path, a string. A relative one set in a file counts from that file's
//!   directory, one set by an environment variable or a flag from the working directory, and
//!   `.` and `..` are resolved as the system would ([`absolute`]); one set at run time must be
//!   absolute, and is refused otherwise.
//! - `doc = "..."`: the field's help, the doc comment when not given.
//! - `kind = "bool" | "integer" | "float" | "string" | "duration" | "size"`: the field's kind
//!   when its type does not say, such as a size type or an enum written as a string.
//! - `user_keyed`: a map whose keys the user picks, one value as a whole, except that a runtime
//!   override keeps the entries it adds, changes or deletes over the files, each key of an entry
//!   until a file changes that key too. Its values need `Default` and `Serialize`: their default
//!   is what a new entry holds.
//!
//!   The entries the map holds by default stay under the map a file gives. The file changes one
//!   key by key, `name = false` takes one out, and `key = false` inside one puts a key that is not
//!   a boolean back to what a new entry holds. A file cannot take out a default entry that is not
//!   a table, or an optional boolean key that a default entry sets, and a write that leaves one
//!   out is refused.
//! - `order`: a list of distinct names whose order is what it sets, such as a precedence. A
//!   runtime override keeps its order over the names the files add or remove: those they remove
//!   leave it, and each they add comes right after the name before it in theirs. When the files
//!   move names they keep, their order is the one in effect.
//!
//! A field's key is its name, or its `#[serde(rename = "...")]`; `#[serde(skip)]` fields are
//! not part of the configuration.
//!
//! [`option_enum!`] declares an option whose value is one of a set of names, [`duration`] reads
//! and writes a duration option, and [`checks`] has the checks many options share.

#![warn(missing_docs)]

// the derive's generated code names `::cascade`, which this makes work inside the crate too
extern crate self as cascade;

pub mod checks;
mod choice;
mod default_entries;
mod describe;
pub mod duration;
mod edit;
mod error;
mod files;
mod layers;
mod loaded;
mod overrides;
mod paths;
mod schema;
mod source;
mod tree;
mod view;
mod watcher;
mod write;

#[cfg(test)]
mod testing;

pub use cascade_derive::Cascade;
pub use choice::choice_text;
pub use describe::{Apply, Cascade, Kind, Shape};
pub use edit::FileEditor;
pub use error::{Error, Invalid};
pub use files::LoadedFile;
pub use layers::{Checked, Layers};
pub use loaded::{Loaded, NotApplied};
pub use overrides::Override;
pub use paths::absolute;
pub use schema::{Field, REDACTED, Schema};
pub use source::Source;
pub use view::{ConfigView, EntryView, FieldView, FileView, OverrideView};
pub use watcher::{ByApply, Change, Watch, Watcher, Written};
pub use write::writability;

#[doc(hidden)]
pub use describe::private as __private;

/// A dotted configuration key, such as `web.authentication.password`.
pub type Key = String;

/// What a whole configuration's type needs: a struct deriving [`Cascade`] that has defaults,
/// serializes, and is shared between threads.
pub trait Root:
  Cascade + Default + Clone + serde::Serialize + serde::de::DeserializeOwned + Send + Sync + 'static
{
}

impl<T> Root for T where
  T: Cascade
    + Default
    + Clone
    + serde::Serialize
    + serde::de::DeserializeOwned
    + Send
    + Sync
    + 'static
{
}

/// Locks a mutex even when a thread panicked while holding it: no update to what it guards is
/// left half-made, so it stays usable.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
  mutex
    .lock()
    .unwrap_or_else(std::sync::PoisonError::into_inner)
}
