//! The reseek daemon: configuration, the HTTP host, authentication and the API.

#![warn(missing_docs)]

pub mod api;
pub mod app;
pub mod auth;
pub mod cli;
pub mod crypto;
pub mod databases;
pub use reseek_shares::{db, entries};
pub mod http;
pub mod logging;
pub use reseek_core::wording::CANCELED;
pub use reseek_core::{activity, error, events, live, state, sync, turns, version, wording};
pub mod services;
pub mod shares;
pub mod transfers;
pub mod ui;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
