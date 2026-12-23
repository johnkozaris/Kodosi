use std::{
    hash::{DefaultHasher, Hash, Hasher},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use screen::link::{self, FromHelper, Message, Pointer, Shape, ToHelper};
use stream::viewer::{Input, KeyAction, modifier};
use stream_encode::{Encoder, Output};
use tokio::{
    io::AsyncWriteExt as _,
    sync::{mpsc, watch},
    time::{Interval, MissedTickBehavior},
};

use crate::desktop::Event;

pub(crate) const MESSAGES: usize = 64;
const LAST_WORDS: Duration = Duration::from_millis(200);

// The viewer sends one paste. Only the helper that installed the text can press the shortcut.
pub(crate) fn paste_keys() -> [Input; 2] {
    [KeyAction::Down, KeyAction::Up].map(|action| Input::Key {
        action,
        key: "v".into(),
        code: "KeyV".into(),
        text: None,
        key_code: 86,
        modifiers: if cfg!(target_os = "macos") {
            modifier::META
        } else {
            modifier::CONTROL
        },
    })
}

/// Runs a session with its line to the host.
pub(crate) fn run(
    places: watch::Receiver<Option<Place>>,
    session: impl AsyncFnOnce(mpsc::Sender<Bytes>),
) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async {
        let (say, saying) = mpsc::channel(MESSAGES);
        let writing = tokio::spawn(write(saying));
        let pointing = tokio::spawn(send_places(places, say.clone()));
        session(say).await;
        pointing.abort();
        drop(tokio::time::timeout(LAST_WORDS, writing).await);
    });
    runtime.shutdown_timeout(Duration::ZERO);
}

pub(crate) fn every(time: Duration) -> Interval {
    let mut interval = tokio::time::interval(time);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    interval
}

pub(crate) fn shape_id(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish() & ((1 << 53) - 1)
}

/// Where the pointer is, and its picture for a host that does not have it yet.
pub(crate) struct Place {
    generation: u64,
    pointer: Option<(Pointer, Bytes)>,
}

pub(crate) type Places = Arc<watch::Sender<Option<Place>>>;

/// The pointer of one capture. Its last place reaches the host even when the line is full now.
pub(crate) struct Cursor {
    places: Places,
    generation: u64,
    shapes: link::CursorCache<Bytes>,
}

impl Cursor {
    pub(crate) fn new(places: Places, generation: u64) -> Self {
        Self {
            places,
            generation,
            shapes: link::CursorCache::default(),
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn follow(&mut self, generation: u64) {
        self.generation = generation;
        self.places.send_replace(None);
    }

    pub(crate) fn learn(&mut self, id: u64, draw: impl FnOnce() -> Option<Shape>) -> Option<u64> {
        if self.shapes.get(id).is_none() {
            let shape = link::json(&FromHelper::Shape { shape: draw()? });
            self.shapes.remember(id, shape);
        }
        Some(id)
    }

    /// Learns a picture whose colours are not multiplied with their alpha.
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) fn learn_pixels(
        &mut self,
        rgba: &[u8],
        (width, height): (u32, u32),
        (x, y): (f64, f64),
        scale: f64,
    ) -> Option<u64> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};

        let id = shape_id((
            rgba,
            width,
            height,
            x.to_bits(),
            y.to_bits(),
            scale.to_bits(),
        ));
        self.learn(id, || {
            Some(Shape {
                id,
                png: STANDARD.encode(png(rgba, width, height)?),
                x: x / scale,
                y: y / scale,
                width: f64::from(width) / scale,
                height: f64::from(height) / scale,
            })
        })
    }

    /// Says whether this is another place than the last one.
    pub(crate) fn show(&self, pointer: Option<Pointer>) -> bool {
        let pointer = pointer.and_then(|at| Some((at, self.shapes.get(at.shape)?)));
        self.places.send_if_modified(|last| {
            let same = last.as_ref().is_some_and(|last| {
                last.generation == self.generation
                    && last.pointer.as_ref().map(|(at, _)| *at) == pointer.map(|(at, _)| at)
            });
            if !same {
                *last = Some(Place {
                    generation: self.generation,
                    pointer: pointer.map(|(at, shape)| (at, shape.clone())),
                });
            }
            !same
        })
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        self.places.send_replace(None);
    }
}

async fn send_places(mut places: watch::Receiver<Option<Place>>, say: mpsc::Sender<Bytes>) {
    let mut known = link::CursorCache::default();
    while places.changed().await.is_ok() {
        while let Ok(room) = say.reserve().await {
            let last = places.borrow_and_update();
            let Some(at) = last.as_ref() else { break };
            if let Some((pointer, shape)) = &at.pointer
                && known.get(pointer.shape).is_none()
            {
                room.send(shape.clone());
                known.remember(pointer.shape, ());
                continue;
            }
            room.send(link::json(&FromHelper::Pointer {
                generation: at.generation,
                pointer: at.pointer.as_ref().map(|(pointer, _)| *pointer),
            }));
            break;
        }
    }
}

pub(crate) type Permitted = Box<dyn Fn() -> bool + Send + Sync>;

// Native capture and encoder callbacks can outlive the session's stop request.
struct Gate {
    stopped: AtomicBool,
    permitted: Permitted,
}

impl Gate {
    fn open(&self) -> bool {
        (self.permitted)() && !self.stopped.load(Ordering::Acquire)
    }
}

struct Pictures {
    gate: Arc<Gate>,
    generation: u64,
    say: mpsc::Sender<Bytes>,
    events: mpsc::UnboundedSender<Event>,
}

impl Output for Pictures {
    fn frame(&self, frame: stream::Encoded) -> bool {
        if frame.is_tile() && self.say.capacity() < 2 {
            return false;
        }
        let Ok(room) = self.say.try_reserve() else {
            return false;
        };
        if !self.gate.open() {
            return false;
        }
        room.send(link::frame(self.generation, &frame));
        true
    }

    fn failed(&self, problem: String) {
        drop(
            self.events
                .send(Event::Failed(Some(self.generation), problem)),
        );
    }

    #[cfg(target_os = "linux")]
    fn redraw(&self) {
        drop(self.events.send(Event::Redraw));
    }
}

pub(crate) struct Frames {
    pub(crate) source: link::Source,
    pub(crate) generation: u64,
    gate: Arc<Gate>,
    output: Arc<dyn Output>,
    encoding: Mutex<Encoding>,
}

pub(crate) struct Encoding {
    pub(crate) encoder: Encoder,
    #[cfg(target_os = "macos")]
    pub(crate) fresh: bool,
}

impl Frames {
    pub(crate) fn new(
        request: link::Capture,
        say: mpsc::Sender<Bytes>,
        events: mpsc::UnboundedSender<Event>,
        permitted: Permitted,
        encoder: fn(stream::Settings, Arc<dyn Output>) -> Encoder,
    ) -> Arc<Self> {
        let gate = Arc::new(Gate {
            stopped: AtomicBool::new(false),
            permitted,
        });
        let output: Arc<dyn Output> = Arc::new(Pictures {
            gate: Arc::clone(&gate),
            generation: request.generation,
            say,
            events,
        });
        Arc::new(Self {
            generation: request.generation,
            source: request.source,
            gate,
            encoding: Mutex::new(Encoding {
                encoder: encoder(request.settings, Arc::clone(&output)),
                #[cfg(target_os = "macos")]
                fresh: true,
            }),
            output,
        })
    }

    pub(crate) fn matches(&self, request: &link::Capture) -> bool {
        self.generation == request.generation && self.source == request.source
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Encoding> {
        self.encoding.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn showing(&self) -> bool {
        self.gate.open()
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn stopped(&self) -> bool {
        self.gate.stopped.load(Ordering::Acquire)
    }

    pub(crate) fn revoke(&self) {
        self.gate.stopped.store(true, Ordering::Release);
    }

    pub(crate) fn failed(&self, problem: String) {
        self.output.failed(problem);
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn encode(
        &self,
        picture: stream_encode::Picture<'_>,
        region: Option<stream::Region>,
        changed: f64,
    ) {
        if self.showing() {
            self.lock().encoder.encode(picture, region, changed);
        }
    }
}

pub(crate) fn is_modifier(code: &str) -> bool {
    matches!(
        code,
        "ShiftLeft"
            | "ShiftRight"
            | "ControlLeft"
            | "ControlRight"
            | "AltLeft"
            | "AltRight"
            | "MetaLeft"
            | "MetaRight"
            | "CapsLock"
            | "Fn"
    )
}

pub(crate) fn single(text: &str) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| characters.next().is_none())
}

#[cfg(any(target_os = "linux", windows))]
pub(crate) fn typed(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(char::is_control)
}

#[cfg(any(target_os = "linux", windows))]
fn png(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

async fn write(mut saying: mpsc::Receiver<Bytes>) {
    let mut output = tokio::io::stdout();
    while let Some(message) = saying.recv().await {
        if output.write_all(&message).await.is_err() || output.flush().await.is_err() {
            return;
        }
    }
}

pub(crate) fn commands() -> mpsc::Receiver<ToHelper> {
    let (heard, hearing) = mpsc::channel(MESSAGES);
    tokio::spawn(async move {
        let mut input = tokio::io::stdin();
        while let Ok(Some(message)) = link::read::<ToHelper>(&mut input).await {
            if let Message::Said(said) = message
                && heard.send(said).await.is_err()
            {
                return;
            }
        }
    });
    hearing
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_callbacks_cannot_publish_after_lock_or_capture_retirement() {
        let (say, mut wire) = mpsc::channel(2);
        let (events, _hearing) = mpsc::unbounded_channel();
        let visible = Arc::new(AtomicBool::new(true));
        let allowed = Arc::clone(&visible);
        let pictures = Pictures {
            gate: Arc::new(Gate {
                stopped: AtomicBool::new(false),
                permitted: Box::new(move || allowed.load(Ordering::Acquire)),
            }),
            generation: 3,
            say,
            events,
        };
        let frame = stream::Encoded {
            codec: stream::Codec::H264,
            kind: stream::FrameKind::Key,
            size: [320, 200],
            mark: None,
            region: None,
            detail: None,
            data: Bytes::from_static(b"picture"),
        };
        assert!(pictures.frame(frame.clone()));
        assert!(wire.try_recv().is_ok());
        visible.store(false, Ordering::Release);
        assert!(!pictures.frame(frame.clone()));
        pictures.gate.stopped.store(true, Ordering::Release);
        visible.store(true, Ordering::Release);
        assert!(!pictures.frame(frame));
        assert!(wire.try_recv().is_err());
    }
}
