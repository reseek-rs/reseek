//! What every engine of reseek is handed: the error its calls answer with, the event stream's
//! hub, the event bus and its log, the state document, and the small pieces they share.

#![warn(missing_docs)]

pub mod activity;
pub mod body;
pub mod crypto;
pub mod error;
pub mod events;
pub mod keyset;
pub mod live;
pub mod outbound;
pub mod state;
pub mod sync;
pub mod turns;
pub mod version;
pub mod wording;

#[cfg(feature = "testing")]
pub mod testing;
