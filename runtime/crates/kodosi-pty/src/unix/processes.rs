//! What the system knows of the programs that run.

use std::path::PathBuf;

use nix::unistd::{self, Pid};

use crate::ProcessStart;

#[cfg_attr(target_os = "linux", path = "processes/linux.rs")]
#[cfg_attr(target_os = "macos", path = "processes/macos.rs")]
mod system;

pub use system::open_files;
use system::process_program;
pub(super) use system::{process_arguments, process_details, process_directory, session_processes};

pub(super) fn process_belongs_to_session(process: i32, session: u32) -> bool {
    process > 0
        && process != unistd::getpid().as_raw()
        && unistd::getsid(Some(Pid::from_raw(process)))
            .is_ok_and(|sid| u32::try_from(sid.as_raw()) == Ok(session))
}

const MAX_OPEN_FILES: usize = 16_384;

pub(super) fn variable(environment: &[String], name: &str) -> Option<String> {
    environment
        .iter()
        .find_map(|entry| entry.strip_prefix(name)?.strip_prefix('='))
        .map(str::to_owned)
}

pub fn process_start(pid: u32) -> Option<ProcessStart> {
    let (arguments, environment) = process_details(pid)?;
    Some(ProcessStart {
        program: process_program(pid)?,
        arguments,
        variables: environment
            .iter()
            .filter_map(|entry| entry.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        directory: process_directory(pid)?,
    })
}

pub fn process_session(pid: u32) -> Option<u32> {
    unistd::getsid(Some(Pid::from_raw(i32::try_from(pid).ok()?)))
        .ok()
        .and_then(|session| u32::try_from(session.as_raw()).ok())
}

pub fn process_group(pid: u32) -> Option<u32> {
    unistd::getpgid(Some(Pid::from_raw(i32::try_from(pid).ok()?)))
        .ok()
        .and_then(|group| u32::try_from(group.as_raw()).ok())
}
