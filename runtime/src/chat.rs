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

#[cfg(feature = "host")]
pub(crate) const MOST_MESSAGE: usize = 64 * 1024;
/// What one session writes to another.
pub(crate) const MOST_RELAYED: usize = 1500;

const fn is_zero(count: &u32) -> bool {
    *count == 0
}
