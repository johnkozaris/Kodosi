//! When the person at the computer last used it. That person comes first.

use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

const FIRST: Duration = Duration::from_secs(1);

static STARTED: OnceLock<Instant> = OnceLock::new();
static TOUCHED: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    u64::try_from(STARTED.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

pub(crate) fn touched() {
    TOUCHED.store(now().max(1), Ordering::Relaxed);
}

pub(crate) fn busy() -> bool {
    let at = TOUCHED.load(Ordering::Relaxed);
    at != 0 && Duration::from_millis(now().saturating_sub(at)) < FIRST
}
