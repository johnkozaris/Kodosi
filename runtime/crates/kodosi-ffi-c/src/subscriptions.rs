//! The views of terminals that the app has open: one for each session, and only the newest.

use std::{
    collections::{HashMap, HashSet},
    ffi::CString,
    sync::{Arc, Mutex},
};

use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{
    KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED, KODOSI_FFI_SESSION_NOT_FOUND,
    KODOSI_FFI_STALE_SUBSCRIPTION,
    callbacks::{Gate, lock},
    instance::Done,
    link::Connected,
};

const MAX_SUBSCRIPTIONS: usize = 4_096;

pub(super) struct SubscriptionState {
    pub(super) session: CString,
    pub(super) id: CString,
    pub(super) generation: u64,
    pub(super) cancel: CancellationToken,
    pub(super) refresh: tokio::sync::Notify,
    pub(super) gate: Gate,
    pub(super) serial: Mutex<()>,
    pub(super) connected: Mutex<Option<Connected>>,
}

impl SubscriptionState {
    pub(super) fn new(
        session: &str,
        id: &str,
        generation: u64,
        cancel: CancellationToken,
    ) -> Result<Self, i32> {
        let name = |name| CString::new(name).map_err(|_| KODOSI_FFI_DESER_FAILED);
        Ok(Self {
            session: name(session)?,
            id: name(id)?,
            generation,
            cancel,
            refresh: tokio::sync::Notify::new(),
            gate: Gate::default(),
            serial: Mutex::default(),
            connected: Mutex::default(),
        })
    }

    pub(super) fn matches(&self, id: &str, generation: u64) -> bool {
        self.id.as_bytes() == id.as_bytes() && self.generation == generation
    }

    /// Runs `call` as long as this view shows that run of its session.
    pub(super) fn showing(&self, incarnation: Uuid, call: impl FnOnce(&Connected) -> Done) -> Done {
        let connected = lock(&self.connected);
        let connected = connected.as_ref().ok_or(KODOSI_FFI_SESSION_NOT_FOUND)?;
        if connected.incarnation != incarnation {
            return Err(KODOSI_FFI_STALE_SUBSCRIPTION);
        }
        call(connected)
    }

    /// From now on nothing calls the app for this view, and it takes no more keys.
    pub(super) fn retire(&self) {
        self.gate.close();
        self.cancel.cancel();
        lock(&self.connected).take();
    }
}

#[derive(Default)]
pub(super) struct Subscriptions {
    pub(super) entries: HashMap<Uuid, Arc<SubscriptionState>>,
    generations: HashMap<Uuid, u64>,
    sessions: HashSet<Uuid>,
}

impl Subscriptions {
    pub(super) fn catalog(&mut self, sessions: HashSet<Uuid>) {
        self.sessions = sessions;
        self.generations
            .retain(|id, _| self.sessions.contains(id) || self.entries.contains_key(id));
    }

    /// Makes this the view of its session and gives back the one that it replaces.
    pub(super) fn open(
        &mut self,
        session: Uuid,
        view: &Arc<SubscriptionState>,
    ) -> Result<Option<Arc<SubscriptionState>>, i32> {
        if !self.sessions.contains(&session) {
            return Err(KODOSI_FFI_SESSION_NOT_FOUND);
        }
        match self.generations.get(&session) {
            Some(last) if view.generation <= *last => return Err(KODOSI_FFI_STALE_SUBSCRIPTION),
            None if self.generations.len() >= MAX_SUBSCRIPTIONS => return Err(KODOSI_FFI_BUSY),
            _ => {}
        }
        self.generations.insert(session, view.generation);
        Ok(self.entries.insert(session, Arc::clone(view)))
    }

    pub(super) fn remove_if(
        &mut self,
        session: Uuid,
        matches: impl FnOnce(&Arc<SubscriptionState>) -> bool,
    ) -> Option<Arc<SubscriptionState>> {
        if !matches(self.entries.get(&session)?) {
            return None;
        }
        if !self.sessions.contains(&session) {
            self.generations.remove(&session);
        }
        self.entries.remove(&session)
    }
}
