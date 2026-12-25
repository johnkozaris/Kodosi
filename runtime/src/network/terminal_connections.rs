//! The encrypted connections between devices: a session and its viewers, calls, files and video.

use std::time::Duration;

use super::{Result, invalid, wire};

mod calls;
mod channel;
#[cfg(feature = "host")]
mod host;
mod link;
mod media;
#[cfg(feature = "host")]
mod pacer;
mod participant;
mod peers;
mod pipe;
mod route;
mod scream;
mod socket;
mod traffic;
mod typing;

#[cfg(feature = "host")]
pub(crate) use calls::{Answering, answer as answer_calls};
pub(crate) use calls::{Lines, ask as ask_computer};
pub(crate) use channel::ChannelKeys;
#[cfg(feature = "host")]
pub(super) use host::Sharing;
#[cfg(feature = "host")]
pub(crate) use host::{Publication, spawn_host};
pub(crate) use link::{Link, Wait, run as run_link};
pub(crate) use participant::connect as connect_remote;
pub(crate) use peers::Peers;
#[cfg(test)]
pub(crate) use pipe::arrived as test_pipe_message;
pub(super) use pipe::open_pipe;
pub(crate) use traffic::{CheckpointCut, RemoteRequest, TerminalControl};
#[cfg(feature = "host")]
pub(crate) use traffic::{
    HostFile, HostRequest, PublicationOutput, PublishedFrame, PublishedStatus,
};
pub(crate) use typing::{Carried, TypingLine, Words, is_too_old};

pub(crate) const STABLE_CONNECTION: Duration = Duration::from_mins(1);
pub(crate) const CONTROL_TIMEOUT: Duration = Duration::from_secs(12);
/// How long the other side may be silent before the person sees that it is.
pub(crate) const LATE: Duration = Duration::from_secs(1);
pub(crate) const RECONNECT_WAIT: Duration = Duration::from_secs(10);
const TRUST_CHECK: Duration = Duration::from_mins(5);
const CHANNEL_SILENCE: Duration = Duration::from_secs(45);
