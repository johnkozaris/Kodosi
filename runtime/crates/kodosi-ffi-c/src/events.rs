//! What the runtime says to the app, in its order, until the app has read it: events, and the frames of pipes.

use std::{
    collections::VecDeque,
    ffi::{c_char, c_void},
    sync::Mutex,
};

use bytes::Bytes;
use tokio::sync::Notify;
use uuid::Uuid;

use super::{
    KODOSI_FFI_PANIC, KODOSI_PIPE_NAME_BYTES,
    callbacks::lock,
    instance::{caught, known},
};

/// While this many bytes wait here, the next events stay in the runtime. It starts again from the
/// whole state when an app is too slow.
const ENOUGH: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Events {
    waiting: Mutex<Waiting>,
    read: Notify,
}

#[derive(Default)]
struct Waiting {
    events: VecDeque<(Option<Uuid>, Bytes)>,
    bytes: usize,
    /// The app knows that something waits, and reads until nothing does.
    told: bool,
}

impl Events {
    /// Takes an event, or a frame with its pipe, and says whether the app has to be told that something waits.
    /// An empty frame says nothing, and the app would take its length for the end.
    pub(super) fn add(&self, pipe: Option<Uuid>, bytes: Bytes) -> bool {
        if bytes.is_empty() {
            return false;
        }
        let mut waiting = lock(&self.waiting);
        waiting.bytes += bytes.len();
        waiting.events.push_back((pipe, bytes));
        !std::mem::replace(&mut waiting.told, true)
    }

    /// Waits until the app has read enough for more to come.
    pub(super) async fn room(&self) {
        loop {
            let read = self.read.notified();
            if lock(&self.waiting).bytes < ENOUGH {
                return;
            }
            read.await;
        }
    }

    /// Moves what comes next into `out` and gives its pipe and its length, or 0 when nothing waits. What does not fit stays.
    pub(super) fn read(&self, out: &mut [u8]) -> (Option<Uuid>, usize) {
        let mut waiting = lock(&self.waiting);
        let Some((pipe, bytes)) = waiting.events.front() else {
            waiting.told = false;
            return (None, 0);
        };
        let (pipe, length) = (*pipe, bytes.len());
        if let Some(out) = out.get_mut(..length) {
            out.copy_from_slice(bytes);
            waiting.events.pop_front();
            waiting.bytes -= length;
            self.read.notify_one();
        }
        (pipe, length)
    }
}

/// Writes what comes next into `out` and gives its length, or 0 when nothing waits: an event as JSON, or a frame of a pipe.
/// The ID of that pipe is then in `pipe`, which has room for `KODOSI_PIPE_NAME_BYTES`, and otherwise `pipe` is empty.
/// What is longer than `capacity` stays, so that the app can ask again with more room.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_next_event(
    handle: *mut c_void,
    pipe: *mut c_char,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    caught(i64::from(KODOSI_FFI_PANIC), || {
        let out = if out.is_null() {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(out, capacity) }
        };
        let Some(instance) = known(handle) else {
            return 0;
        };
        let (from, length) = instance.state.events.read(out);
        let mut name = [0; KODOSI_PIPE_NAME_BYTES];
        if let Some(from) = from {
            from.hyphenated().encode_lower(&mut name);
        }
        unsafe { pipe.cast::<[u8; KODOSI_PIPE_NAME_BYTES]>().write(name) };
        i64::try_from(length).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_app_hears_once_and_reads_events_and_frames_in_one_order() {
        let events = Events::default();
        let pipe = Some(Uuid::now_v7());
        let mut out = [0; 8];
        assert!(!events.add(pipe, Bytes::new()));
        assert!(events.add(None, Bytes::from_static(b"event")));
        assert!(
            !events.add(pipe, Bytes::from_static(b"long frame")),
            "it reads on by itself"
        );
        assert_eq!(
            (events.read(&mut out), &out[..5]),
            ((None, 5), &b"event"[..])
        );
        assert_eq!(
            events.read(&mut out),
            (pipe, 10),
            "it does not fit and stays"
        );
        let mut more = [0; 10];
        assert_eq!((events.read(&mut more), &more), ((pipe, 10), b"long frame"));
        assert_eq!(events.read(&mut out), (None, 0));
        assert!(
            events.add(None, vec![0; ENOUGH].into()),
            "it read all and hears again"
        );
        let slow = tokio::time::timeout(std::time::Duration::ZERO, events.room()).await;
        assert!(slow.is_err(), "the next ones wait in the runtime");
        assert_eq!(events.read(&mut vec![0; ENOUGH]), (None, ENOUGH));
        events.room().await;
    }
}
