use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use futures_util::{SinkExt as _, StreamExt as _};
use shared_browser::link::{Address, EncodedFrame, EngineTab, FromEngine, ToEngine};
use stream::{Encoded, FrameKind};
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

const REPORTS_WAITING: usize = 1024;
const FRAMES_WAITING: usize = 4;

#[derive(Clone)]
pub(crate) struct Link {
    reports: mpsc::Sender<Message>,
    layers: Arc<Layers>,
    frames: mpsc::Sender<Queued>,
    pub(crate) sound: mpsc::Sender<crate::sound::Chunk>,
    active: Arc<Mutex<HashMap<i64, Active>>>,
}

#[derive(Default)]
struct Layers {
    pending: Mutex<VecDeque<(i64, Message)>>,
    ready: Notify,
}

impl Layers {
    fn replace(&self, window: i64, update: Option<Message>) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        pending.retain(|(id, _)| *id != window);
        if let Some(update) = update {
            pending.push_back((window, update));
            self.ready.notify_one();
        }
    }

    async fn next(&self) -> Message {
        loop {
            self.ready.notified().await;
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((_, message)) = pending.pop_front() {
                if !pending.is_empty() {
                    self.ready.notify_one();
                }
                return message;
            }
        }
    }
}

#[derive(Default)]
struct Active {
    tab: i64,
    video: Option<Arc<()>>,
    preview: Option<Arc<()>>,
}

impl Active {
    fn producer(&mut self, still: bool) -> &mut Option<Arc<()>> {
        if still {
            &mut self.preview
        } else {
            &mut self.video
        }
    }
}

struct Queued {
    lifetime: Weak<()>,
    message: Message,
}

impl Queued {
    fn current(self) -> Option<Message> {
        (self.lifetime.strong_count() != 0).then_some(self.message)
    }
}

impl Link {
    pub(crate) fn tabs(&self, tabs: Vec<EngineTab>) -> bool {
        self.send(&FromEngine::Tabs { tabs })
    }

    pub(crate) fn forget_layer(&self, window: i64) {
        self.layers.replace(window, None);
    }

    pub(crate) fn send(&self, report: &FromEngine) -> bool {
        if let FromEngine::Layer { window, .. } | FromEngine::NoLayer { window, .. } = report {
            let Ok(text) = serde_json::to_string(report) else {
                return false;
            };
            self.layers.replace(*window, Some(Message::text(text)));
            return true;
        }
        let Ok(room) = self.reports.try_reserve() else {
            return false;
        };
        let Ok(text) = serde_json::to_string(report) else {
            return false;
        };
        if let FromEngine::Tabs { tabs } = report {
            let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
            *active = tabs
                .iter()
                .filter(|tab| tab.selection.is_some())
                .map(|tab| {
                    let page = active
                        .remove(&tab.window)
                        .filter(|page| page.tab == tab.id)
                        .unwrap_or_else(|| Active {
                            tab: tab.id,
                            ..Active::default()
                        });
                    (tab.window, page)
                })
                .collect();
        }
        room.send(Message::text(text));
        true
    }

    pub(crate) fn stop(&self, window: i64, still: bool) {
        if let Some(page) = self
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_mut(&window)
        {
            page.producer(still).take();
        }
    }

    pub(crate) fn pictures(&self, window: i64, tab: i64, still: bool) -> Option<Arc<Pictures>> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let page = active.get_mut(&window).filter(|page| page.tab == tab)?;
        let lifetime = page.producer(still).insert(Arc::default());
        Some(Arc::new(Pictures {
            window,
            still,
            link: self.clone(),
            lifetime: Arc::downgrade(lifetime),
            broken: AtomicBool::new(false),
        }))
    }
}

pub(crate) struct Pictures {
    window: i64,
    still: bool,
    link: Link,
    lifetime: Weak<()>,
    broken: AtomicBool,
}

impl stream_encode::Output for Pictures {
    fn frame(&self, picture: Encoded) -> bool {
        if self.lifetime.strong_count() == 0 {
            return true;
        }
        if picture.kind != FrameKind::Key && self.broken.load(Ordering::Acquire) {
            return false;
        }
        if picture.is_tile() && self.link.frames.capacity() < 2 {
            return false;
        }
        let Ok(room) = self.link.frames.try_reserve() else {
            if !picture.is_tile() {
                self.broken.store(true, Ordering::Release);
            }
            return false;
        };
        let frame = EncodedFrame {
            window: self.window,
            still: self.still,
            picture,
        };
        room.send(Queued {
            lifetime: self.lifetime.clone(),
            message: Message::binary(frame.to_message()),
        });
        self.broken.store(false, Ordering::Release);
        true
    }

    fn failed(&self, problem: String) {
        if self.still {
            return;
        }
        let _active = self
            .link
            .active
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.lifetime.strong_count() != 0 {
            self.link.send(&FromEngine::Failed {
                window: self.window,
                problem,
            });
        }
    }
}

pub(crate) fn connect(address: Address) -> Link {
    let (reports, waiting_reports) = mpsc::channel(REPORTS_WAITING);
    let (frames, waiting_frames) = mpsc::channel(FRAMES_WAITING);
    let (sound, hearing) = mpsc::channel(6);
    let layers = Arc::<Layers>::default();
    let updates = Arc::clone(&layers);
    let started = std::thread::Builder::new()
        .name("kodosi-link".to_owned())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            if let Ok(runtime) = runtime {
                runtime.block_on(carry(
                    address,
                    waiting_reports,
                    waiting_frames,
                    hearing,
                    updates,
                ));
            }
            crate::engine::post(ToEngine::Quit);
        });
    if started.is_err() {
        crate::engine::post(ToEngine::Quit);
    }
    Link {
        reports,
        layers,
        sound,
        frames,
        active: Arc::default(),
    }
}

async fn carry(
    address: Address,
    mut reports: mpsc::Receiver<Message>,
    mut frames: mpsc::Receiver<Queued>,
    mut hearing: mpsc::Receiver<crate::sound::Chunk>,
    layers: Arc<Layers>,
) {
    let url = format!("ws://127.0.0.1:{}{}", address.port, address.path());
    let Ok((socket, _)) = tokio_tungstenite::connect_async(url).await else {
        return;
    };
    let (mut sink, mut source) = socket.split();
    loop {
        let outgoing = tokio::select! {
            biased;
            incoming = source.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(command) = serde_json::from_str::<ToEngine>(&text) {
                        crate::engine::post(command);
                    }
                    continue;
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => continue,
            },
            layer = layers.next() => Some(layer),
            report = reports.recv() => report,
            media = next_media(&mut frames, &mut hearing) => media,
        };
        let Some(outgoing) = outgoing else { return };
        if sink.send(outgoing).await.is_err() {
            return;
        }
    }
}

async fn next_media(
    frames: &mut mpsc::Receiver<Queued>,
    hearing: &mut mpsc::Receiver<crate::sound::Chunk>,
) -> Option<Message> {
    loop {
        let message = tokio::select! {
            chunk = hearing.recv() => chunk?.encode().map(Message::binary),
            frame = frames.recv() => frame?.current(),
        };
        if message.is_some() {
            return message;
        }
    }
}
