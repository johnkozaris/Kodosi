//! The terminal window in which a command runs.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{RawMode, Resizes, size};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{RawMode, Resizes, size};
