//! The sleep of a computer.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

pub use imp::{Awake, can_sleep, on_battery, sleep, sleeps_with_its_screen};

pub enum Sleep {
    Starts,
    Ended,
}
