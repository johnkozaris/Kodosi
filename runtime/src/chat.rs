//! The chat of a session. Its contract with the apps stands here, and the host's side in `host`.

mod draft;
mod facts;
mod frames;
mod from_note;
#[cfg(feature = "host")]
mod host;
mod items;
mod questions;
mod steps;
mod transcript;

pub use draft::{ChatDraft, DraftAction, joined};
pub use facts::*;
pub use frames::*;
pub use from_note::FromNote;
#[cfg(feature = "host")]
pub(crate) use host::*;
pub use items::*;
pub use questions::*;
pub use steps::*;
pub(crate) use transcript::transcript;

pub const MOST_MESSAGE_ID: usize = 64;
#[cfg(feature = "host")]
pub(crate) const MOST_MESSAGE: usize = 64 * 1024;
/// What one session writes to another.
pub(crate) const MOST_RELAYED: usize = 1500;

pub fn is_message_id(id: &str) -> bool {
    (1..=MOST_MESSAGE_ID).contains(&id.len())
}

pub const SMALL_PICTURE_SIDE: u32 = 640;

const fn is_zero(count: &u32) -> bool {
    *count == 0
}
