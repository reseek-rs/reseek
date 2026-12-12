//! The reseek daemon: configuration, the HTTP host, authentication and the API.

#![warn(missing_docs)]

/// Why an operation the user or the daemon canceled ended, as reseek tells it.
pub(crate) const CANCELED: &str = "the operation was canceled";

pub mod activity;
pub mod analysis;
pub mod api;
pub mod app;
pub mod auth;
pub mod cli;
pub use reseek_config as config;
pub mod crypto;
pub mod databases;
pub use reseek_shares::{db, entries};
pub mod error;
pub mod events;
pub mod files;
pub mod http;
pub mod jobs;
pub mod live;
pub mod logging;
pub mod messaging;
pub mod network;
pub mod profile;
pub mod relay;
pub use reseek_config::{paths, safety};
pub mod scripts;
pub mod searches;
pub mod services;
pub mod shares;
pub mod state;
pub mod sync;
pub mod telemetry;
pub mod transfers;
pub mod turns;
pub mod ui;
pub mod users;
pub mod version;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
