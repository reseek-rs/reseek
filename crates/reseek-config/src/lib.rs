//! The configuration of reseek: every option, how the layers are loaded, what is valid, and how
//! values are shown without their secrets. With it are where reseek keeps its files and the rules
//! for paths from elsewhere, which the options name and their checks apply.

#![warn(missing_docs)]

pub mod addresses;
pub mod api_key;
pub mod cidr;
pub(crate) use cascade::duration;
pub mod enums;
pub mod load;
pub mod mode;
mod options;
pub mod paths;
pub mod redact;
pub mod safety;
pub mod template;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod validate;
pub mod view;

pub use options::*;
