//! The calls into the app. None runs after the runtime, the view or the watch it belongs to has ended.

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

use bytes::Bytes;
use kodosi_runtime::{terminal, text};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    KODOSI_FFI_OK, KODOSI_FFI_STALE, KodosiCallbacks, MOST_BYTES, events::Events, video::Watch,
    views::View,
};

thread_local! {
    static CALLBACK_GATES: RefCell<Vec<*const Gate>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy)]
pub(super) struct UserData(pub(super) *mut c_void);
unsafe impl Send for UserData {}
unsafe impl Sync for UserData {}
impl UserData {
    pub(super) fn get(self) -> *mut c_void {
        self.0
    }
}

pub(super) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<GateState>,
    idle: Condvar,
}
#[derive(Default)]
struct GateState {
    closed: bool,
    active: usize,
}
pub(super) struct Permit<'a>(&'a Gate);
impl Gate {
    pub(super) fn enter(&self) -> Option<Permit<'_>> {
        let mut state = lock(&self.state);
        if state.closed {
            return None;
        }
        state.active += 1;
        Some(Permit(self))
    }
    pub(super) fn close(&self) {
        lock(&self.state).closed = true;
    }
    pub(super) fn is_done(&self) -> bool {
        let state = lock(&self.state);
        state.closed && state.active == 0
    }
    pub(super) fn wait(&self) {
        let idle = self
            .idle
            .wait_while(lock(&self.state), |state| state.active != 0)
            .unwrap_or_else(PoisonError::into_inner);
        drop(idle);
    }
}
impl Drop for Permit<'_> {
    fn drop(&mut self) {
        let mut state = lock(&self.0.state);
        state.active -= 1;
        if state.active == 0 {
            self.0.idle.notify_all();
        }
    }
}
pub(super) struct CallbackScope;
impl CallbackScope {
    pub(super) fn enter(gate: &Gate) -> Self {
        CALLBACK_GATES.with_borrow_mut(|gates| gates.push(gate));
        Self
    }
    pub(super) fn within(gate: &Gate) -> bool {
        CALLBACK_GATES.with_borrow(|gates| gates.iter().any(|held| std::ptr::eq(*held, gate)))
    }
}
impl Drop for CallbackScope {
    fn drop(&mut self) {
        CALLBACK_GATES.with_borrow_mut(Vec::pop);
    }
}

pub(super) struct State {
    pub(super) callbacks: KodosiCallbacks,
    pub(super) userdata: UserData,
    pub(super) gate: Gate,
    pub(super) serial: Mutex<()>,
    pub(super) cancel: CancellationToken,
    pub(super) events: Events,
    pub(super) views: Mutex<HashMap<u64, Arc<View>>>,
    pub(super) watches: Mutex<HashMap<Uuid, Arc<Watch>>>,
}
impl State {
    pub(super) fn new(callbacks: KodosiCallbacks, userdata: UserData) -> Self {
        Self {
            callbacks,
            userdata,
            gate: Gate::default(),
            serial: Mutex::default(),
            cancel: CancellationToken::new(),
            events: Events::default(),
            views: Mutex::default(),
            watches: Mutex::default(),
        }
    }

    pub(super) fn view(&self, number: u64) -> Result<Arc<View>, i32> {
        let view = lock(&self.views).get(&number).cloned();
        view.ok_or(KODOSI_FFI_STALE)
    }

    pub(super) fn ended(&self, view: &View) {
        view.retire();
        lock(&self.views).remove(&view.number);
    }

    pub(super) fn callback<R>(&self, view: Option<&View>, action: impl FnOnce() -> R) -> Option<R> {
        let _serial = lock(view.map_or(&self.serial, |view| &view.serial));
        let _permit = self.gate.enter()?;
        let _view = match view {
            Some(view) => Some(view.gate.enter()?),
            None => None,
        };
        let _scope = CallbackScope::enter(&self.gate);
        Some(action())
    }
    pub(super) fn event(&self, mut event: Value) {
        text::render(&mut event, text::language());
        let Ok(bytes) = serde_json::to_vec(&event) else {
            return;
        };
        let kind = event.get("type").and_then(Value::as_str);
        if bytes.len() > MOST_BYTES {
            tracing::warn!(
                kind,
                bytes = bytes.len(),
                "an event was too long for the app, so it went nowhere"
            );
            return;
        }
        self.tell(None, bytes.into());
    }

    /// Something for the app to read: an event, or a frame of a pipe.
    pub(super) fn tell(&self, pipe: Option<Uuid>, bytes: Bytes) {
        if self.events.add(pipe, bytes)
            && let Some(callback) = self.callbacks.on_events
        {
            self.callback(None, || unsafe { callback(self.userdata.get()) });
        }
    }

    pub(super) fn control(&self, view: &View, mut payload: Value) {
        text::render(&mut payload, text::language());
        let (Some(callback), Ok(bytes)) = (
            self.callbacks.on_terminal_control,
            serde_json::to_vec(&payload),
        ) else {
            return;
        };
        self.callback(Some(view), || unsafe {
            callback(
                view.number,
                bytes.as_ptr(),
                bytes.len(),
                self.userdata.get(),
            );
        });
    }

    pub(super) fn resized(&self, view: &View, resize: terminal::Resize) {
        let mut payload = json!(resize);
        payload["type"] = "term.resize".into();
        self.control(view, payload);
    }

    pub(super) fn closed(&self, view: &View, reason: &text::Text) {
        self.control(view, json!({"type":"term.closed","reason":reason}));
    }

    pub(super) fn result(&self, view: &View, result: i32) {
        if let Some(callback) = self.callbacks.on_terminal_connect_result {
            self.callback(Some(view), || unsafe {
                callback(view.number, result, self.userdata.get());
            });
        }
    }

    pub(super) fn checkpoint(&self, view: &View, checkpoint: &terminal::Checkpoint) -> bool {
        let bytes = checkpoint.snapshot();
        self.callbacks.on_terminal_checkpoint.and_then(|callback| {
            self.callback(Some(view), || unsafe {
                callback(
                    view.number,
                    checkpoint.rows(),
                    checkpoint.cols(),
                    checkpoint.console,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                )
            })
        }) == Some(KODOSI_FFI_OK)
    }

    pub(super) fn data(&self, view: &View, bytes: &[u8]) {
        if let Some(callback) = self.callbacks.on_terminal_data {
            self.callback(Some(view), || unsafe {
                callback(
                    view.number,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                );
            });
        }
    }

    pub(super) fn close(&self) {
        self.gate.close();
        self.cancel.cancel();
        for (_, view) in lock(&self.views).drain() {
            view.retire();
        }
        for (_, watch) in lock(&self.watches).drain() {
            watch.retire();
        }
    }
}
