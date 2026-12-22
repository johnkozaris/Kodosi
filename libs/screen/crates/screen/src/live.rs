mod capture;
mod control;
mod helper;
mod mailbox;

use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use stream::{
    Codec, EncoderCommand, Flow, Pacer, Region, Size, Viewing,
    viewer::{Pressed, Viewer},
};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    host::{Catalog, Reading, Showing, Started, desktop_ended},
    link::{
        self, Access, Away, FromHelper, MOST_CLIPBOARD, Notice, Pointer, Shape, Source, Sources,
        ToHelper, WindowId,
    },
    wire::{State, ToScreen},
};

use capture::{Capture, RETRY_CAPTURE};
use control::InitialGesture;
use helper::{HELPER_MESSAGES, QUIT_LIMIT, write_commands};
pub(crate) use mailbox::Mailbox;

const TICK: Duration = Duration::from_millis(100);
const IDLE: Duration = Duration::from_mins(1);
const RENEW_IDLE: Duration = Duration::from_secs(3);
const ASK_SETTLES: Duration = Duration::from_secs(10);

fn tokio_now() -> Instant {
    tokio::time::Instant::now().into_std()
}

pub(crate) struct WindowViewer {
    pub binding: u64,
    pub begin_input: Box<dyn Fn(u64) -> bool + Send + Sync>,
}

pub(crate) enum Event {
    Join {
        window: Option<WindowViewer>,
        viewer: Viewer,
        seat: u64,
        open: oneshot::Sender<()>,
        seated: oneshot::Sender<()>,
        mailbox: Arc<Mailbox>,
    },
    Message {
        viewer: String,
        seat: u64,
        message: ToScreen,
    },
    Leave {
        viewer: String,
        seat: u64,
    },
    Show(Wanted),
    Catalog(oneshot::Sender<(watch::Receiver<Catalog>, mpsc::Sender<Event>)>),
    AbortBinding(u64),
    Fence {
        id: u64,
        target: Option<WindowId>,
        generation: u64,
        writer: Option<String>,
        operator: Option<String>,
        reply: oneshot::Sender<bool>,
    },
    Access(oneshot::Sender<Access>),
    Ask,
    Renew(oneshot::Sender<bool>),
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Screen,
    Window(String),
}

struct Seat {
    viewer: Viewer,
    window: Option<WindowViewer>,
    number: u64,
    _open: oneshot::Sender<()>,
    mailbox: Arc<Mailbox>,
    size: Option<Size>,
    command_key: bool,
    watching: bool,
    look: Option<Region>,
    has_sources: bool,
    fresh_after: u32,
    fresh: bool,
    initial: Option<InitialGesture>,
}

pub(crate) struct Calls {
    pub(crate) notice: Arc<dyn Fn(&[String]) -> Notice + Send + Sync>,
    pub(crate) stopped: Arc<dyn Fn() + Send + Sync>,
    pub(crate) problem: Arc<dyn Fn(&str) + Send + Sync>,
}

pub(crate) struct Live {
    helper: mpsc::Sender<ToHelper>,
    pending: Vec<ToHelper>,
    owner: Option<String>,
    owners: watch::Receiver<Option<String>>,
    child: Option<tokio::process::Child>,
    showing: Option<Showing>,
    encodable: Vec<Codec>,
    largest: (f64, f64),
    access: Access,
    away: Option<Away>,
    calls: Calls,
    flow: Flow,
    pacer: Pacer,
    seats: HashMap<String, Seat>,
    sources: Sources,
    source: Option<Source>,
    wanted: Wanted,
    chosen: bool,
    pointer: Option<Pointer>,
    copied: Option<String>,
    shapes: link::CursorCache<Shape>,
    control: Option<String>,
    pressed: Pressed,
    capture: Option<Capture>,
    generation: u64,
    capture_failed_at: Option<Instant>,
    failure: Option<String>,
    resizing: Option<(f64, f64)>,
    dirty: bool,
    idle_since: Option<Instant>,
    asked: Option<Instant>,
    access_waiters: Vec<oneshot::Sender<Access>>,
    catalog: watch::Sender<Catalog>,
    priority: mpsc::Sender<Event>,
    handoffs: mpsc::Receiver<Event>,
    authorized: Arc<AtomicU64>,
    pinned: Option<(u64, WindowId)>,
    operator: Option<String>,
    writer: Option<(String, u64, u64)>,
    fence: Option<Fence>,
    serial: u64,
}

struct Fence {
    writer: Option<(String, u64, u64)>,
    ending: bool,
    reply: oneshot::Sender<bool>,
}

impl Live {
    pub(crate) fn new(
        started: Started,
        wanted: Wanted,
        calls: Calls,
        owner: Option<String>,
        owners: watch::Receiver<Option<String>>,
    ) -> (Self, Reading) {
        let (helper, writing) = mpsc::channel(HELPER_MESSAGES);
        let authorized = Arc::new(AtomicU64::new(0));
        tokio::spawn(write_commands(
            started.writer,
            writing,
            Arc::clone(&authorized),
        ));
        let (priority, handoffs) = mpsc::channel(4);
        let now = tokio_now();
        let live = Self {
            helper,
            pending: Vec::new(),
            owner,
            owners,
            child: started.child,
            showing: started.showing,
            encodable: started.encodable,
            largest: (f64::from(started.largest.0), f64::from(started.largest.1)),
            access: started.access,
            away: started.away,
            calls,
            flow: Flow::new(),
            pacer: Pacer::new(now),
            seats: HashMap::new(),
            sources: Sources::default(),
            source: None,
            wanted,
            chosen: false,
            pointer: None,
            copied: None,
            shapes: link::CursorCache::default(),
            control: None,
            pressed: Pressed::default(),
            capture: None,
            generation: 0,
            capture_failed_at: None,
            failure: None,
            resizing: None,
            dirty: false,
            idle_since: Some(now),
            asked: None,
            access_waiters: Vec::new(),
            catalog: watch::channel(Catalog {
                access: started.access,
                away: started.away,
                ..Catalog::default()
            })
            .0,
            priority,
            handoffs,
            authorized,
            pinned: None,
            operator: None,
            writer: None,
            fence: None,
            serial: 0,
        };
        (live, started.reader)
    }

    pub(crate) async fn run(mut self, mut reader: Reading, mut events: mpsc::Receiver<Event>) {
        let (heard, mut hearing) = mpsc::channel(HELPER_MESSAGES);
        tokio::spawn(async move {
            while let Ok(Some(message)) = link::read::<FromHelper>(&mut reader).await {
                if heard.send(message).await.is_err() {
                    return;
                }
            }
        });
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut owners = self.owners.clone();
        let mut owners_open = true;
        loop {
            if let Ok(change) = self.handoffs.try_recv() {
                if !self.handle(change) || !self.flush().await {
                    break;
                }
                continue;
            }
            let going = tokio::select! {
                Some(change) = self.handoffs.recv() => self.handle(change),
                event = events.recv() => event.is_some_and(|event| self.handle(event)),
                message = hearing.recv() => message.is_some_and(|message| self.hear(message)),
                _ = tick.tick() => self.tick(),
                () = desktop_ended(&mut self.showing) => false,
                changed = owners.changed(), if owners_open => {
                    owners_open = changed.is_ok();
                    *owners.borrow_and_update() == self.owner
                }
            };
            if !going || !self.flush().await {
                break;
            }
        }
        self.authorized.store(0, Ordering::Release);
        self.seats.clear();
        self.release_inputs();
        self.say(ToHelper::Quit);
        self.flush().await;
        drop(self.helper);
        if let Some(mut child) = self.child.take() {
            drop(tokio::time::timeout(QUIT_LIMIT, child.wait()).await);
        }
    }

    fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Join {
                window,
                viewer,
                seat,
                open,
                seated,
                mailbox,
            } => {
                if self.pinned.map(|(id, _)| id) != window.as_ref().map(|w| w.binding)
                    || self.fence.as_ref().is_some_and(|f| f.ending)
                {
                    return true;
                }
                if seated.send(()).is_err() {
                    return true;
                }
                let replaced = self.seats.insert(
                    viewer.id.clone(),
                    Seat {
                        viewer,
                        window,
                        initial: None,
                        number: seat,
                        _open: open,
                        mailbox,
                        size: None,
                        command_key: false,
                        watching: false,
                        look: None,
                        has_sources: false,
                        fresh_after: self.flow.latest(),
                        fresh: false,
                    },
                );
                if let Some(replaced) = replaced {
                    self.flow.leave(&replaced.viewer.id);
                    self.changed_watchers();
                }
            }
            Event::Message {
                viewer,
                seat,
                message,
            } => {
                if self.sits(&viewer, seat) {
                    self.message(&viewer, message);
                }
            }
            Event::Leave { viewer, seat } => {
                if self.sits(&viewer, seat) {
                    self.seats.remove(&viewer);
                    self.flow.leave(&viewer);
                    self.changed_watchers();
                }
            }
            Event::Show(wanted) => {
                if self.pinned.is_some() {
                    return true;
                }
                self.wanted = wanted;
                self.chosen = false;
                self.show(self.pick());
            }
            Event::Catalog(reply) => {
                drop(reply.send((self.catalog.subscribe(), self.priority.clone())));
            }
            Event::AbortBinding(id) => return self.pinned.is_none_or(|(current, _)| current != id),
            Event::Fence {
                id,
                target,
                generation,
                writer,
                operator,
                reply,
            } => {
                if self.fence.is_some() || !self.can_bind(id, target, generation) {
                    let _ = reply.send(false);
                    return true;
                }
                let writer = match writer {
                    Some(viewer) => {
                        let Some(seat) = self.seats.get(&viewer).filter(|s| s.watching) else {
                            let _ = reply.send(false);
                            return true;
                        };
                        Some((viewer, seat.number, generation))
                    }
                    None => None,
                };
                self.authorized.store(0, Ordering::Release);
                self.release_inputs();
                self.writer = None;
                for (id, seat) in &mut self.seats {
                    if !writer.as_ref().is_some_and(|(name, number, turn)| {
                        name == id
                            && seat.number == *number
                            && seat.initial.as_ref().is_some_and(|g| g.generation == *turn)
                    }) {
                        seat.initial = None;
                    }
                }
                self.copied = None;
                if self.pinned.is_none() || target.is_none() {
                    for viewer in self.seats.keys() {
                        self.flow.leave(viewer);
                    }
                    self.seats.clear();
                    self.operator = target.and(operator);
                    self.changed_watchers();
                    self.show(None);
                }
                if let Some(target) = target {
                    self.pinned = Some((id, target));
                    self.show(Some(Source::Window { id: target.id }));
                }
                self.serial = self.serial.wrapping_add(1);
                self.say(ToHelper::Fence {
                    serial: self.serial,
                    target,
                    writing: writer.is_some(),
                });
                self.fence = Some(Fence {
                    writer,
                    ending: target.is_none(),
                    reply,
                });
                self.dirty = true;
            }
            Event::Access(reply) => {
                if self.access_waiters.is_empty() && self.helper.try_send(ToHelper::Look).is_err() {
                    let _ = reply.send(self.access);
                } else {
                    self.access_waiters.push(reply);
                }
            }
            Event::Ask => {
                self.asked = Some(tokio_now());
                self.say(ToHelper::Ask);
            }
            Event::Renew(reply) => {
                let renews = self.renews(tokio_now());
                let _ = reply.send(renews);
                return !renews;
            }
            Event::Stop => return false,
        }
        true
    }

    /// The seat belongs to the newest pipe of the viewer.
    fn sits(&self, viewer: &str, seat: u64) -> bool {
        let current = self.seats.get(viewer);
        current.is_some_and(|current| current.number == seat)
    }

    fn renews(&self, now: Instant) -> bool {
        !self.access.screen
            && self.pinned.is_none()
            && self.seats.is_empty()
            && self.flow.is_empty()
            && self
                .asked
                .is_none_or(|at| now.duration_since(at) >= ASK_SETTLES)
            && self
                .idle_since
                .is_some_and(|since| now.duration_since(since) >= RENEW_IDLE)
    }

    fn message(&mut self, viewer: &str, message: ToScreen) {
        let now = tokio_now();
        match message {
            ToScreen::Watch {
                size,
                decoders,
                anchors,
                opened,
                command_key,
            } => {
                let Some(seat) = self.seats.get_mut(viewer) else {
                    return;
                };
                let viewing = Viewing {
                    decoders: &decoders,
                    anchors,
                };
                let (pictures, local) = (&seat.mailbox.pictures, seat.viewer.local);
                let start_video = self.flow.watch(viewer, viewing, pictures, local, now);
                seat.size = Some(size);
                seat.command_key = command_key;
                if start_video {
                    seat.mailbox.forget_cursors();
                    seat.initial = None;
                    seat.fresh_after = self.flow.latest();
                    seat.fresh = false;
                    seat.watching = true;
                    seat.has_sources = false;
                }
                if opened {
                    self.raise_pace(now);
                }
                if self.control.is_none()
                    || (opened && self.pressed.idle() && self.writer.is_none())
                {
                    self.take_control(viewer);
                }
                if start_video {
                    self.changed_watchers();
                    self.start_video(now);
                } else {
                    self.update_capture();
                    self.dirty = true;
                }
            }
            ToScreen::Detail { tile } => self.flow.detail(viewer, tile, now),
            ToScreen::Ack { frame } => {
                self.flow.ack(viewer, frame, now);
                if let Some(seat) = self.seats.get_mut(viewer)
                    && frame.wrapping_sub(seat.fresh_after) > 0
                    && frame.wrapping_sub(seat.fresh_after)
                        <= self.flow.latest().wrapping_sub(seat.fresh_after)
                {
                    seat.fresh = true;
                    if let Some((id, number, turn)) = &self.writer
                        && id == viewer
                        && seat.number == *number
                        && let Some(gesture) = seat.initial.take()
                        && *turn == gesture.generation
                        && now.duration_since(gesture.at) < Duration::from_secs(2)
                        && self.available()
                        && self.access.input
                        && self.capture.is_some()
                        && self.resizing.is_none()
                    {
                        for event in gesture.events {
                            self.input(viewer, event, now);
                        }
                    }
                }
            }
            ToScreen::Rate { bitrate } => {
                if let Some(bitrate) = self
                    .flow
                    .rate(viewer, bitrate, self.control.as_deref(), now)
                {
                    self.encode(EncoderCommand::Bitrate(bitrate));
                }
            }
            ToScreen::Lost { frame } => {
                self.flow.lost(viewer, frame, now);
                self.ask_if_needed(now);
            }
            ToScreen::Keyframe => {
                if let Some(ask) = self.flow.reset(viewer, now) {
                    self.ask(ask);
                }
            }
            ToScreen::Size { size } => {
                if let Some(seat) = self.seats.get_mut(viewer) {
                    seat.size = Some(size);
                    self.update_capture();
                }
            }
            ToScreen::Input { input } => {
                if self.pinned.is_some() || !self.access.input || !self.available() {
                    return;
                }
                self.input(viewer, input, now);
            }
            ToScreen::WindowInput { input, generation } => {
                self.window_input(viewer, generation, input, now);
            }
            ToScreen::Show { source } => {
                if self.pinned.is_none() && self.sources.size(source).is_some() {
                    self.raise_pace(now);
                    self.chosen = true;
                    self.show(Some(source));
                }
            }
            ToScreen::Paste { text } => {
                if self.pinned.is_some()
                    || !self.available()
                    || !self.access.input
                    || !self.seats.get(viewer).is_some_and(|seat| seat.watching)
                    || text.is_empty()
                    || text.len() > MOST_CLIPBOARD
                    || text.contains('\0')
                {
                    return;
                }
                if self.take_control(viewer) {
                    self.update_capture();
                }
                self.raise_pace(now);
                self.say(ToHelper::Paste { text });
            }
            ToScreen::Look {
                source,
                region,
                claim,
            } => {
                if self.visible_source() != Some(source) {
                    return;
                }
                let look = region.and_then(|region| self.within(region));
                let Some(seat) = self.seats.get_mut(viewer).filter(|seat| seat.watching) else {
                    return;
                };
                seat.look = look;
                if self.control.as_deref() != Some(viewer) {
                    if self.pinned.is_some() || !claim || !self.available() {
                        return;
                    }
                    self.take_control(viewer);
                }
                self.raise_pace(now);
                self.update_capture();
            }
        }
    }

    fn tick(&mut self) -> bool {
        let now = tokio_now();
        if self
            .capture_failed_at
            .is_some_and(|at| now.duration_since(at) >= RETRY_CAPTURE)
        {
            self.capture_failed_at = None;
            self.update_capture();
        }
        if let Some(bitrate) = self.flow.steer(self.control.as_deref(), now) {
            self.encode(EncoderCommand::Bitrate(bitrate));
        }
        if let Some(pace) = self.pacer.settle(now) {
            self.encode(EncoderCommand::Pace(pace));
        }
        let hopeless = self.flow.hopeless(now);
        if !hopeless.is_empty() {
            for viewer in hopeless {
                self.seats.remove(&viewer);
            }
            self.changed_watchers();
        }
        self.flow.tell_unchanged(now);
        self.ask_if_needed(now);
        let marks = self.flow.held();
        if !marks.is_empty() {
            self.encode(EncoderCommand::Held(marks));
        }
        if self.dirty {
            self.publish();
        }
        if self.flow.is_empty() && self.pinned.is_none() && self.catalog.receiver_count() == 0 {
            let since = *self.idle_since.get_or_insert(now);
            return now.duration_since(since) < IDLE;
        }
        self.idle_since = None;
        true
    }

    fn publish(&mut self) {
        self.dirty = false;
        if self.capture.is_none() {
            self.resizing = None;
        }
        let shown = self.source.and_then(|source| {
            let (width, height, _) = self.sources.size(source)?;
            Some((self.visible_source()?, (width, height)))
        });
        let (width, height) = self
            .resizing
            .or_else(|| shown.map(|(_, size)| size))
            .unwrap_or_default();
        let control = self.control.as_deref();
        let mut copied = self
            .copied
            .take()
            .filter(|_| control.is_some_and(|control| self.seats.contains_key(control)));
        let shape = self.pointer.and_then(|at| self.shapes.get(at.shape));
        for (viewer, seat) in self.seats.iter_mut().filter(|(_, seat)| seat.watching) {
            let generation = self
                .writer
                .as_ref()
                .filter(|(id, number, _)| id == viewer && seat.number == *number)
                .map(|(_, _, generation)| *generation);
            let allowed = if self.pinned.is_some() {
                generation.is_some()
            } else {
                control == Some(viewer.as_str())
            };
            seat.mailbox.put(
                State {
                    sources: (!std::mem::replace(&mut seat.has_sources, true)).then(|| {
                        if self.pinned.is_some() {
                            Sources::default()
                        } else {
                            let mut public = self.sources.clone();
                            for window in &mut public.windows {
                                window.native = 0;
                                window.pid = 0;
                                window.x = 0.0;
                                window.y = 0.0;
                            }
                            public
                        }
                    }),
                    source: shown.map(|(source, _)| source),
                    width,
                    height,
                    pointer: self.pointer,
                    shapes: Vec::new(),
                    access: self.access,
                    away: self.away,
                    control: allowed,
                    generation,
                    copied: if control == Some(viewer.as_str()) {
                        copied.take()
                    } else {
                        None
                    },
                },
                shape,
            );
        }
    }
}

#[cfg(test)]
mod tests;
