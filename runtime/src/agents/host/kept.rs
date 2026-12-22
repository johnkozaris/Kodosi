//! What was read from a program, the shell or the disk, and stays at hand.

use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Instant,
};

/// One reading. All who ask for it at the same time share it.
pub(super) struct Kept<T> {
    last: Mutex<Option<(Instant, T)>>,
    reading: tokio::sync::Mutex<()>,
}

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self {
            last: Mutex::new(None),
            reading: tokio::sync::Mutex::default(),
        }
    }
}

impl<T: Clone> Kept<T> {
    /// What was read last, and when. It waits for nothing.
    pub(super) fn last(&self) -> Option<(Instant, T)> {
        lock(&self.last).clone()
    }

    /// The last reading while it is `good`, else what `read` brings.
    pub(super) async fn get(
        &self,
        good: impl FnOnce(Instant, &T) -> bool,
        read: impl Future<Output = T>,
    ) -> T {
        let _reading = self.reading.lock().await;
        if let Some((at, value)) = self.last()
            && good(at, &value)
        {
            return value;
        }
        let value = read.await;
        *lock(&self.last) = Some((Instant::now(), value.clone()));
        value
    }

    /// Forgets the last reading, and one that is on its way.
    pub(super) async fn forget(&self) {
        let _reading = self.reading.lock().await;
        *lock(&self.last) = None;
    }
}

/// Readings by what they are about.
pub(super) struct KeptBy<K, T>(Mutex<HashMap<K, Arc<Kept<T>>>>);

impl<K, T> Default for KeptBy<K, T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<K: Eq + Hash, T> KeptBy<K, T> {
    pub(super) fn of(&self, key: K) -> Arc<Kept<T>> {
        Arc::clone(lock(&self.0).entry(key).or_default())
    }

    /// Forgets the others, also those that are still being read.
    pub(super) fn keep_only(&self, wanted: impl Fn(&K) -> bool) {
        lock(&self.0).retain(|key, _| wanted(key));
    }
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
