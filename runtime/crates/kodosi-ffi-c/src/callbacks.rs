//! The calls into the app. None runs after the runtime, the view or the watch it belongs to has ended.

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};

use kodosi_runtime::{terminal, text};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    KODOSI_FFI_OK, KODOSI_FFI_STALE_SUBSCRIPTION, KODOSI_MAX_FRAME_BYTES,
    KODOSI_TERMINAL_CONTROL_MAX_BYTES, KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES, KodosiCallbacks,
    subscriptions::{SubscriptionState, Subscriptions},
    video::Watch,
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
    pub(super) subscriptions: Mutex<Subscriptions>,
    pub(super) watches: Mutex<HashMap<Uuid, Arc<Watch>>>,
}
fn id_in(value: &Value, name: &str) -> Option<Uuid> {
    Uuid::parse_str(value.get(name)?.as_str()?).ok()
}

impl State {
    pub(super) fn new(callbacks: KodosiCallbacks, userdata: UserData) -> Self {
        Self {
            callbacks,
            userdata,
            gate: Gate::default(),
            serial: Mutex::default(),
            cancel: CancellationToken::new(),
            subscriptions: Mutex::default(),
            watches: Mutex::default(),
        }
    }

    pub(super) fn subscription(
        &self,
        session: Uuid,
        id: &str,
        generation: u64,
    ) -> Result<Arc<SubscriptionState>, i32> {
        lock(&self.subscriptions)
            .entries
            .get(&session)
            .filter(|entry| entry.matches(id, generation) && !entry.cancel.is_cancelled())
            .cloned()
            .ok_or(KODOSI_FFI_STALE_SUBSCRIPTION)
    }

    /// Lets go of this view. A newer one of the same session stays.
    pub(super) fn ended(&self, session: Uuid, view: &Arc<SubscriptionState>) {
        view.retire();
        lock(&self.subscriptions).remove_if(session, |entry| Arc::ptr_eq(entry, view));
    }

    pub(super) fn callback<R>(
        &self,
        subscription: Option<&SubscriptionState>,
        action: impl FnOnce() -> R,
    ) -> Option<R> {
        let _serial = lock(subscription.map_or(&self.serial, |view| &view.serial));
        let _permit = self.gate.enter()?;
        let _subscription = match subscription {
            Some(subscription) => Some(subscription.gate.enter()?),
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
        if bytes.len() > KODOSI_MAX_FRAME_BYTES {
            tracing::warn!(
                kind,
                bytes = bytes.len(),
                "an event was too long for the app, so it went nowhere"
            );
            return;
        }
        if kind == Some("sessions.snapshot")
            && let Some(sessions) = event.get("sessions").and_then(Value::as_array)
        {
            let sessions = sessions.iter().filter_map(|session| id_in(session, "id"));
            lock(&self.subscriptions).catalog(sessions.collect());
        }
        if kind.is_some_and(|kind| kind.starts_with("term.") && kind != "term.notification")
            && let Some(session) = id_in(&event, "sessionId")
        {
            let entry = lock(&self.subscriptions).entries.get(&session).cloned();
            if let Some(entry) = entry {
                self.send_control(&entry, &event);
            }
        }
        if let Some(callback) = self.callbacks.on_event {
            self.callback(None, || unsafe {
                callback(bytes.as_ptr(), bytes.len(), self.userdata.get());
            });
        }
    }
    pub(super) fn control(&self, subscription: &SubscriptionState, mut payload: Value) {
        text::render(&mut payload, text::language());
        self.send_control(subscription, &payload);
    }

    pub(super) fn resized(&self, subscription: &SubscriptionState, resize: terminal::Resize) {
        let mut payload = json!(resize);
        payload["type"] = "term.resize".into();
        self.send_control(subscription, &payload);
    }

    pub(super) fn closed(&self, subscription: &SubscriptionState, reason: &text::Text, last: u64) {
        let payload = json!({"type":"term.closed","reason":reason,"finalSequence":last});
        self.control(subscription, payload);
    }

    fn send_control(&self, subscription: &SubscriptionState, payload: &Value) {
        let Ok(bytes) = serde_json::to_vec(payload) else {
            return;
        };
        if bytes.len() > KODOSI_TERMINAL_CONTROL_MAX_BYTES {
            return;
        }
        if let Some(callback) = self.callbacks.on_terminal_control {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    bytes.as_ptr(),
                    bytes.len(),
                    self.userdata.get(),
                );
            });
        }
    }
    pub(super) fn result(&self, subscription: &SubscriptionState, result: i32) {
        if let Some(callback) = self.callbacks.on_terminal_connect_result {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    result,
                    self.userdata.get(),
                );
            });
        }
    }
    pub(super) fn checkpoint(
        &self,
        subscription: &SubscriptionState,
        checkpoint: &terminal::Checkpoint,
        next_sequence: u64,
    ) -> bool {
        let bytes = checkpoint.snapshot();
        if bytes.is_empty() || bytes.len() > KODOSI_TERMINAL_SNAPSHOT_MAX_BYTES {
            return false;
        }
        self.callbacks.on_terminal_checkpoint.and_then(|callback| {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    next_sequence,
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
    pub(super) fn data(&self, subscription: &SubscriptionState, sequence: u64, bytes: &[u8]) {
        if let Some(callback) = self.callbacks.on_terminal_data {
            self.callback(Some(subscription), || unsafe {
                callback(
                    subscription.session.as_ptr(),
                    subscription.id.as_ptr(),
                    subscription.generation,
                    sequence,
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
        for (_, subscription) in lock(&self.subscriptions).entries.drain() {
            subscription.retire();
        }
        for (_, watch) in lock(&self.watches).drain() {
            watch.retire();
        }
    }
}
