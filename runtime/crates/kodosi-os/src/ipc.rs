//! Connections between the programs of one person on one computer.

use std::io;

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;

pub use imp::{Endpoint, Listener, Stream, connect, connect_file, peer_pid, private_dir};

pub type ReadHalf = tokio::io::ReadHalf<Stream>;
pub type WriteHalf = tokio::io::WriteHalf<Stream>;

/// A namespace or a role, as a part of a name on every system.
fn checked(part: &str) -> io::Result<&str> {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    if part.is_empty() || part.len() > 64 || !part.bytes().all(plain) {
        return Err(crate::fs::invalid("invalid local endpoint name"));
    }
    Ok(part)
}

#[cfg(test)]
mod tests;
