//! The runtime's events in their order, until the app has read them.

use std::{collections::VecDeque, ffi::c_void, sync::Mutex};

use tokio::sync::Notify;

use super::{
    KODOSI_FFI_PANIC,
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
    events: VecDeque<Vec<u8>>,
    bytes: usize,
    /// The app knows that something waits, and reads until nothing does.
    told: bool,
}

impl Events {
    /// Says whether the app has to be told that something waits.
    pub(super) fn add(&self, event: Vec<u8>) -> bool {
        let mut waiting = lock(&self.waiting);
        waiting.bytes += event.len();
        waiting.events.push_back(event);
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

    /// Moves the next event into `out` and gives its length, or 0 when none waits. One that does
    /// not fit stays.
    pub(super) fn read(&self, out: &mut [u8]) -> usize {
        let mut waiting = lock(&self.waiting);
        let Some(event) = waiting.events.front() else {
            waiting.told = false;
            return 0;
        };
        let length = event.len();
        if let Some(out) = out.get_mut(..length) {
            out.copy_from_slice(event);
            waiting.events.pop_front();
            waiting.bytes -= length;
            self.read.notify_one();
        }
        length
    }
}

/// Writes the next event into `out` and gives its length, or 0 when none waits. One that is longer
/// than `capacity` stays, so that the app can ask again with more room.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kodosi_next_event(
    handle: *mut c_void,
    out: *mut u8,
    capacity: usize,
) -> i64 {
    caught(i64::from(KODOSI_FFI_PANIC), || {
        let out = if out.is_null() {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(out, capacity) }
        };
        let length = known(handle).map_or(0, |instance| instance.state.events.read(out));
        i64::try_from(length).unwrap_or(i64::MAX)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_app_hears_once_and_reads_everything_in_order() {
        let events = Events::default();
        let mut out = [0; 8];
        assert!(events.add(b"first".to_vec()));
        assert!(!events.add(b"the second".to_vec()), "it reads on by itself");
        assert_eq!((events.read(&mut out), &out[..5]), (5, &b"first"[..]));
        assert_eq!(events.read(&mut out), 10, "it does not fit and stays");
        let mut more = [0; 10];
        assert_eq!((events.read(&mut more), &more), (10, b"the second"));
        assert_eq!(events.read(&mut out), 0);
        assert!(events.add(vec![0; ENOUGH]), "it read all and hears again");
        let slow = tokio::time::timeout(std::time::Duration::ZERO, events.room()).await;
        assert!(slow.is_err(), "the next ones wait in the runtime");
        assert_eq!(events.read(&mut vec![0; ENOUGH]), ENOUGH);
        events.room().await;
    }
}
