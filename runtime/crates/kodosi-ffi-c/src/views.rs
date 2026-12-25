//! The views of terminals that the app has open. Each has a number of its own.

use std::sync::Mutex;

use tokio_util::sync::CancellationToken;

use super::{
    KODOSI_FFI_SESSION_NOT_FOUND,
    callbacks::{Gate, lock},
    instance::Done,
    link::Connected,
};

pub(super) struct View {
    pub(super) number: u64,
    pub(super) cancel: CancellationToken,
    pub(super) refresh: tokio::sync::Notify,
    pub(super) gate: Gate,
    pub(super) serial: Mutex<()>,
    pub(super) connected: Mutex<Option<Connected>>,
}

impl View {
    pub(super) fn new(number: u64, cancel: CancellationToken) -> Self {
        Self {
            number,
            cancel,
            refresh: tokio::sync::Notify::new(),
            gate: Gate::default(),
            serial: Mutex::default(),
            connected: Mutex::default(),
        }
    }

    /// Runs `call` as long as this view shows its terminal.
    pub(super) fn showing(&self, call: impl FnOnce(&Connected) -> Done) -> Done {
        let connected = lock(&self.connected);
        connected
            .as_ref()
            .map_or(Err(KODOSI_FFI_SESSION_NOT_FOUND), call)
    }

    /// From now on nothing calls the app for this view, and it takes no more keys.
    pub(super) fn retire(&self) {
        self.gate.close();
        self.cancel.cancel();
        lock(&self.connected).take();
    }
}
