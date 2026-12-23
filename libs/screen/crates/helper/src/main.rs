#![cfg_attr(windows, windows_subsystem = "windows")]

mod common;
#[cfg(any(target_os = "macos", windows))]
mod copies;
mod desktop;
mod keys;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod session;
#[cfg(any(target_os = "linux", windows))]
mod taking;
mod touch;
#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(target_os = "macos")]
    mac::run();
    #[cfg(target_os = "linux")]
    linux::run();
    #[cfg(windows)]
    windows::run();
}
