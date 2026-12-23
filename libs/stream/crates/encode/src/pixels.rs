use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::JoinHandle,
    time::Instant,
};

use stream::Region;

use crate::{Output, Picture, Settings, detail};

pub(crate) struct Pixels {
    pub(crate) bgra: Arc<Vec<u8>>,
    pub(crate) width: usize,
    pub(crate) height: usize,
    pub(crate) region: Option<Region>,
    pub(crate) ticket: Option<detail::Ticket>,
}

pub(crate) struct Slot {
    pub(crate) settings: Settings,
    pub(crate) picture: Option<Pixels>,
    #[cfg(target_os = "linux")]
    pub(crate) converted: Option<crate::vaapi::Converted>,
    pub(crate) changed: f64,
    pub(crate) spare: Vec<u8>,
    #[cfg(target_os = "linux")]
    pub(crate) spare_surface: Option<crate::vaapi::Surface>,
    #[cfg(target_os = "linux")]
    pub(crate) gpu_stopped: bool,
    pub(crate) key: bool,
    pub(crate) stop: bool,
}

pub(crate) type Shared = Arc<(Mutex<Slot>, Condvar)>;

pub(crate) fn lock(shared: &Shared) -> MutexGuard<'_, Slot> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn wait<'a>(
    shared: &'a Shared,
    slot: MutexGuard<'a, Slot>,
    until: Option<Instant>,
) -> MutexGuard<'a, Slot> {
    let ready = &shared.1;
    match until {
        Some(at) => {
            ready
                .wait_timeout(slot, at.saturating_duration_since(Instant::now()))
                .unwrap_or_else(PoisonError::into_inner)
                .0
        }
        None => ready.wait(slot).unwrap_or_else(PoisonError::into_inner),
    }
}

pub(crate) struct Encoder {
    shared: Shared,
    pub(crate) detail: detail::Layer,
    worker: Option<JoinHandle<()>>,
}

impl Encoder {
    pub(crate) fn start(
        settings: Settings,
        output: Arc<dyn Output>,
        work: impl FnOnce(&Shared) + Send + 'static,
    ) -> Self {
        let slot = Slot {
            settings,
            picture: None,
            #[cfg(target_os = "linux")]
            converted: None,
            changed: 0.0,
            spare: Vec::new(),
            #[cfg(target_os = "linux")]
            spare_surface: None,
            #[cfg(target_os = "linux")]
            gpu_stopped: false,
            key: false,
            stop: false,
        };
        let shared: Shared = Arc::new((Mutex::new(slot), Condvar::new()));
        let working = Arc::clone(&shared);
        let worker = std::thread::Builder::new()
            .name("kodosi-encoder".to_owned())
            .spawn(move || work(&working))
            .ok();
        Self {
            shared,
            detail: detail::Layer::new(settings, output),
            worker,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) const fn shared(&self) -> &Shared {
        &self.shared
    }

    fn change<R>(&self, change: impl FnOnce(&mut Slot) -> R) -> R {
        let result = change(&mut lock(&self.shared));
        self.shared.1.notify_one();
        result
    }

    pub(crate) fn want_key(&self) {
        self.change(|slot| slot.key = true);
    }

    pub(crate) fn configure(&mut self, settings: Settings) {
        self.detail.enable(settings.format.detail);
        self.detail.set_bitrate(settings.bitrate);
        self.change(|slot| slot.settings = settings);
    }

    pub(crate) fn encode(&self, picture: Picture<'_>, region: Option<Region>, changed: f64) {
        let Picture::Pixels {
            bgra,
            width,
            height,
        } = picture;
        let (even_width, even_height) = (width & !1, height & !1);
        let Some(bytes) = width
            .checked_mul(height)
            .and_then(|count| count.checked_mul(4))
        else {
            return;
        };
        if even_width < 2 || even_height < 2 || bgra.len() < bytes {
            return;
        }
        if changed == 0.0
            && self
                .detail
                .unchanged((width, height), region, Some(&bgra[..bytes]))
        {
            return;
        }
        let mut kept = {
            let mut slot = lock(&self.shared);
            #[cfg(target_os = "linux")]
            if let Some(waiting) = slot.converted.take() {
                slot.spare_surface = Some(waiting.surface);
            }
            slot.picture
                .take()
                .and_then(|waiting| Arc::into_inner(waiting.bgra))
                .unwrap_or_else(|| std::mem::take(&mut slot.spare))
        };
        kept.clear();
        if width == even_width {
            kept.extend_from_slice(&bgra[..even_height * width * 4]);
        } else {
            kept.reserve(even_height * even_width * 4);
            for row in bgra.chunks_exact(width * 4).take(even_height) {
                kept.extend_from_slice(&row[..even_width * 4]);
            }
        }
        let bgra = Arc::new(kept);
        let (ticket, spare) = self
            .detail
            .share(&bgra, (even_width, even_height), region, changed);
        self.change(|slot| {
            if let Some(spare) = spare {
                slot.spare = spare;
            }
            slot.picture = Some(Pixels {
                ticket,
                bgra,
                width: even_width,
                height: even_height,
                region,
            });
            slot.changed = (slot.changed + changed).min(1.0);
        });
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.change(|slot| slot.stop = true);
        if let Some(worker) = self.worker.take() {
            drop(worker.join());
        }
    }
}
