//! Events: the bus that hands each raised event to its subscribers, and the event log that
//! keeps them in `events.db` for the events API.

mod bus;
pub mod log;
mod samples;
mod service;

pub use bus::{EventBus, panic_message};
pub use log::EventLog;
pub use service::EventService;
