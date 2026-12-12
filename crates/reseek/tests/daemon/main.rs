//! The tests that boot the in-memory daemon of the `testing` feature, one module per domain.

#![allow(clippy::unwrap_used, reason = "a test fails at the unwrap that breaks")]

mod analysis;
mod auth;
mod downloads;
mod messaging;
mod network;
mod peers;
mod relay;
mod scripts;
mod searches;
mod support;
mod telemetry;
mod uploads;
mod users;
