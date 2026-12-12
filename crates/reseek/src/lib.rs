//! The reseek daemon: configuration, the HTTP host, authentication and the API.

#![warn(missing_docs)]

pub use reseek_analysis as analysis;
pub mod api;
pub mod app;
pub mod auth;
pub mod cli;
pub use reseek_config as config;
pub mod crypto;
pub mod databases;
pub use reseek_files as files;
pub use reseek_shares::{db, entries};
pub mod http;
pub use reseek_jobs as jobs;
pub use reseek_network as network;
pub mod logging;
pub use reseek_config::{paths, safety};
pub use reseek_core::wording::CANCELED;
pub use reseek_core::{activity, error, events, live, state, sync, turns, version, wording};
pub use reseek_messaging as messaging;
pub use reseek_peers as peers;
pub use reseek_peers::profile;
pub use reseek_relay as relay;
pub use reseek_scripts as scripts;
pub use reseek_searches as searches;
pub mod services;
pub mod shares;
pub use reseek_telemetry as telemetry;
pub mod transfers;
pub mod ui;
pub use reseek_users as users;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
