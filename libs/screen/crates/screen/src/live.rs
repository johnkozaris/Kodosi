mod capture;
mod control;
mod helper;

use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

use stream::{
    Flow, Region, Size, Viewing,
    pipe::{self, Place, Room, Step},
    viewer::{Pressed, Receipt},
};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    host::{Catalog, Reading, Started},
    link::{
        self, Access, Away, CursorCache, FromHelper, MOST_CLIPBOARD, Notice, Pointer, Shape,
        Source, Sources, ToHelper,
    },
    wire::{Motion, State, ToScreen},
};

use capture::{Capture, RETRY_CAPTURE};
pub(crate) use control::Bind;
use control::{Bound, Gesture};
use helper::Line;

type News = pipe::News<State, Motion>;

const TICK: Duration = Duration::from_millis(100);
const IDLE: Duration = Duration::from_mins(1);
const RENEW_IDLE: Duration = Duration::from_secs(3);
const ASK_SETTLES: Duration = Duration::from_secs(10);
const HEARD: usize = 256;

fn tokio_now() -> Instant {
    tokio::time::Instant::now().into_std()
}

/// What the viewer of a window that someone holds has to do with it.
pub(crate) struct WindowViewer {
    pub binding: u64,
    /// Asks for the window for this viewer, after this generation.
    pub begin_input: Box<dyn Fn(u64) -> bool + Send + Sync>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Screen,
    Window(String),
}

struct Seat {
    place: Place<State, Motion>,
    window: Option<WindowViewer>,
    size: Option<Size>,
    command_key: bool,
    watching: bool,
    look: Option<Region>,
    has_sources: bool,
    /// The pictures of pointers that the viewer has.
    given: CursorCache<()>,
    /// The viewer sees what the screen shows now once it has a picture after this one.
    fresh_after: u32,
    fresh: bool,
    gesture: Option<Gesture>,
}

pub(crate) struct Calls {
    pub(crate) notice: Arc<dyn Fn(&[String]) -> Notice + Send + Sync>,
    pub(crate) stopped: Arc<dyn Fn() + Send + Sync>,
    pub(crate) problem: Arc<dyn Fn(&str) + Send + Sync>,
}

/// One run of the screen helper, and who watches what it shows.
pub(crate) struct Live {
    line: Line,
    over: bool,
    owner: Option<String>,
    #[cfg(target_os = "linux")]
    showing: Option<crate::desktop::Showing>,
    largest: (f64, f64),
    access: Access,
    away: Option<Away>,
    calls: Calls,
    flow: Flow,
    seats: HashMap<String, Seat>,
    sources: Sources,
    source: Option<Source>,
    wanted: Wanted,
    chosen: bool,
    pointer: Option<Pointer>,
    copied: Option<String>,
    shapes: CursorCache<Shape>,
    control: Option<String>,
    pressed: Pressed,
    capture: Option<Capture>,
    generation: u64,
    failed_at: Option<Instant>,
    failure: Option<String>,
    resizing: Option<(f64, f64)>,
    dirty: bool,
    idle_since: Option<Instant>,
    asked: Option<Instant>,
    looking: Vec<oneshot::Sender<Access>>,
    pub(crate) catalog: watch::Sender<Catalog>,
    bound: Option<Bound>,
    serial: u64,
}

impl Room for Live {
    type Said = ToScreen;
    type State = State;
    type Motion = Motion;

    fn place(&self, viewer: &str) -> Option<u64> {
        self.seats.get(viewer).map(|seat| seat.place.number)
    }

    fn said(&mut self, viewer: &str, said: ToScreen) {
        self.message(viewer, said);
    }

    fn left(&mut self, viewer: &str) {
        self.seats.remove(viewer);
        self.flow.leave(viewer);
        self.changed_watchers();
    }
}

impl Live {
    pub(crate) fn new(
        started: Started,
        wanted: Wanted,
        calls: Calls,
        owner: Option<String>,
    ) -> (Self, Reading) {
        let live = Self {
            line: Line::new(started.writer, started.child),
            over: false,
            owner,
            #[cfg(target_os = "linux")]
            showing: started.showing,
            largest: (f64::from(started.largest.0), f64::from(started.largest.1)),
            access: started.access,
            away: started.away,
            calls,
            flow: Flow::new(started.encodable),
            seats: HashMap::new(),
            sources: Sources::default(),
            source: None,
            wanted,
            chosen: false,
            pointer: None,
            copied: None,
            shapes: CursorCache::default(),
            control: None,
            pressed: Pressed::default(),
            capture: None,
            generation: 0,
            failed_at: None,
            failure: None,
            resizing: None,
            dirty: false,
            idle_since: Some(tokio_now()),
            asked: None,
            looking: Vec::new(),
            catalog: watch::Sender::new(Catalog {
                access: started.access,
                away: started.away,
                ..Catalog::default()
            }),
            bound: None,
            serial: 0,
        };
        (live, started.reader)
    }

    pub(crate) async fn run(
        mut self,
        mut reader: Reading,
        mut steps: mpsc::Receiver<Step<Self>>,
        mut owners: watch::Receiver<Option<String>>,
    ) {
        let (heard, mut hearing) = mpsc::channel(HEARD);
        tokio::spawn(async move {
            while let Ok(Some(message)) = link::read::<FromHelper>(&mut reader).await {
                if heard.send(message).await.is_err() {
                    return;
                }
            }
        });
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while !self.over {
            tokio::select! {
                step = steps.recv() => match step {
                    Some(step) => step(&mut self),
                    None => self.over = true,
                },
                message = hearing.recv() => match message {
                    Some(message) => self.hear(message),
                    None => self.over = true,
                },
                written = self.line.write() => self.over |= !written,
                _ = tick.tick() => self.tick(),
                #[cfg(target_os = "linux")]
                Some(()) = async {
                    self.showing.as_mut()?.ended().await;
                    Some(())
                } => self.over = true,
                Ok(_) = owners.wait_for(|owner| *owner != self.owner) => self.over = true,
            }
            let commands = self.flow.commands(self.control.as_deref(), tokio_now());
            for command in commands {
                self.say(ToHelper::Encoder { command });
            }
            self.over |= self.line.hangs();
        }
        self.line.take_back();
        self.seats.clear();
        self.release_inputs();
        self.say(ToHelper::Quit);
        self.line.end().await;
    }

    fn say(&mut self, message: ToHelper) {
        self.line.say(message, false);
    }

    pub(crate) fn stop(&mut self) {
        self.over = true;
    }

    /// Says no if the screen has no place for this viewer now.
    pub(crate) fn join(
        &mut self,
        place: Place<State, Motion>,
        window: Option<WindowViewer>,
    ) -> bool {
        let bound = self.bound.as_ref();
        if bound.map(|bound| bound.id) != window.as_ref().map(|window| window.binding)
            || bound.is_some_and(Bound::ends)
        {
            return false;
        }
        let viewer = place.viewer.id.clone();
        let seat = Seat {
            place,
            window,
            size: None,
            command_key: false,
            watching: false,
            look: None,
            has_sources: false,
            given: CursorCache::default(),
            fresh_after: self.flow.latest(),
            fresh: false,
            gesture: None,
        };
        if self.seats.insert(viewer.clone(), seat).is_some() {
            self.flow.leave(&viewer);
            self.changed_watchers();
        }
        true
    }

    pub(crate) fn want(&mut self, wanted: Wanted) {
        if self.bound.is_none() {
            self.wanted = wanted;
            self.chosen = false;
            self.show(self.pick());
        }
    }

    /// The helper looks at the computer again before it answers.
    pub(crate) fn look(&mut self, reply: oneshot::Sender<Access>) {
        if self.looking.is_empty() {
            self.say(ToHelper::Look);
        }
        self.looking.push(reply);
    }

    pub(crate) fn ask(&mut self) {
        self.asked = Some(tokio_now());
        self.say(ToHelper::Ask);
    }

    /// Ends a helper that may not record, once nobody needs it, for one that may know better.
    pub(crate) fn renew(&mut self) -> bool {
        let since = |at: Option<Instant>| at.map(|at| tokio_now().duration_since(at));
        self.over |= !self.access.screen
            && self.bound.is_none()
            && self.seats.is_empty()
            && since(self.asked).is_none_or(|asked| asked >= ASK_SETTLES)
            && since(self.idle_since).is_some_and(|idle| idle >= RENEW_IDLE);
        self.over
    }

    fn message(&mut self, viewer: &str, message: ToScreen) {
        let now = tokio_now();
        match message {
            ToScreen::Watch {
                size,
                viewing,
                opened,
                command_key,
            } => self.watch(viewer, size, viewing, opened, command_key, now),
            ToScreen::Receipt(receipt) => {
                self.flow.receipt(viewer, receipt, now);
                if let Receipt::Ack { frame } = receipt {
                    self.shown(viewer, frame, now);
                }
            }
            ToScreen::Size { size } => {
                if let Some(seat) = self.seats.get_mut(viewer) {
                    seat.size = Some(size);
                    self.update_capture();
                }
            }
            ToScreen::Input { input } => {
                if self.bound.is_none() && self.access.input && self.available() {
                    self.input(viewer, input, now);
                }
            }
            ToScreen::WindowInput { input, generation } => {
                self.window_input(viewer, generation, input, now);
            }
            ToScreen::Show { source } => {
                if self.bound.is_none() && self.sources.size(source).is_some() {
                    self.flow.acted(now);
                    self.chosen = true;
                    self.show(Some(source));
                }
            }
            ToScreen::Paste { text } => self.paste(viewer, text, now),
            ToScreen::Look {
                source,
                region,
                claim,
            } => {
                if self.visible_source() == Some(source) {
                    self.look_at(viewer, region, claim, now);
                }
            }
        }
    }

    fn watch(
        &mut self,
        viewer: &str,
        size: Size,
        viewing: Viewing,
        opened: bool,
        command_key: bool,
        now: Instant,
    ) {
        let Some(seat) = self.seats.get_mut(viewer) else {
            return;
        };
        let (place, latest) = (&seat.place, self.flow.latest());
        let (pictures, local) = (&place.mailbox.pictures, place.viewer.local);
        let new = self.flow.watch(viewer, viewing, pictures, local, now);
        seat.size = Some(size);
        seat.command_key = command_key;
        if new {
            seat.given = CursorCache::default();
            seat.gesture = None;
            (seat.fresh_after, seat.fresh) = (latest, false);
            seat.watching = true;
            seat.has_sources = false;
        }
        if opened {
            self.flow.acted(now);
        }
        let held = self.bound.as_ref().is_some_and(Bound::has_writer);
        if self.control.is_none() || (opened && self.pressed.idle() && !held) {
            self.take_control(viewer);
        }
        if new {
            self.changed_watchers();
        } else {
            self.update_capture();
            self.dirty = true;
        }
    }

    fn paste(&mut self, viewer: &str, text: String, now: Instant) {
        if self.bound.is_some()
            || !self.available()
            || !self.access.input
            || !self.watches(viewer)
            || text.is_empty()
            || text.len() > MOST_CLIPBOARD
            || text.contains('\0')
        {
            return;
        }
        if self.take_control(viewer) {
            self.update_capture();
        }
        self.flow.acted(now);
        self.say(ToHelper::Paste { text });
    }

    /// The viewer looks at a part of the screen, and takes the control with it if they `claim` it.
    fn look_at(&mut self, viewer: &str, region: Option<Region>, claim: bool, now: Instant) {
        let look = region.and_then(|region| self.within(region));
        let Some(seat) = self.seats.get_mut(viewer).filter(|seat| seat.watching) else {
            return;
        };
        seat.look = look;
        if self.control.as_deref() != Some(viewer) {
            if self.bound.is_some() || !claim || !self.available() {
                return;
            }
            self.take_control(viewer);
        }
        self.flow.acted(now);
        self.update_capture();
    }

    fn watches(&self, viewer: &str) -> bool {
        self.seats.get(viewer).is_some_and(|seat| seat.watching)
    }

    fn tick(&mut self) {
        let now = tokio_now();
        if self
            .failed_at
            .take_if(|at| now.duration_since(*at) >= RETRY_CAPTURE)
            .is_some()
        {
            self.update_capture();
        }
        let gone = self.flow.tick(now);
        if !gone.is_empty() {
            for viewer in gone {
                self.seats.remove(&viewer);
            }
            self.changed_watchers();
        }
        if self.dirty {
            self.publish();
        }
        if self.flow.is_empty() && self.bound.is_none() && self.catalog.receiver_count() == 0 {
            let since = *self.idle_since.get_or_insert(now);
            self.over |= now.duration_since(since) >= IDLE;
        } else {
            self.idle_since = None;
        }
        self.over |= self.bound.as_ref().is_some_and(|bound| bound.hangs(now));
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
            .or(shown.map(|(_, size)| size))
            .unwrap_or_default();
        let control = self.control.as_deref();
        let mut copied = self
            .copied
            .take()
            .filter(|_| control.is_some_and(|control| self.seats.contains_key(control)));
        let shape = self.pointer.and_then(|at| self.shapes.get(at.shape));
        for (viewer, seat) in self.seats.iter_mut().filter(|(_, seat)| seat.watching) {
            let generation = self
                .bound
                .as_ref()
                .and_then(|bound| bound.generation_of(viewer, seat.place.number));
            let controls = control == Some(viewer.as_str());
            let mut state = State {
                sources: (!std::mem::replace(&mut seat.has_sources, true)).then(|| {
                    if self.bound.is_some() {
                        Sources::default()
                    } else {
                        self.sources.public()
                    }
                }),
                source: shown.map(|(source, _)| source),
                width,
                height,
                pointer: self.pointer,
                shapes: Vec::new(),
                access: self.access,
                away: self.away,
                control: if self.bound.is_some() {
                    generation.is_some()
                } else {
                    controls
                },
                generation,
                copied: if controls { copied.take() } else { None },
            };
            let given = &mut seat.given;
            seat.place.mailbox.put(|news| {
                if let Some(News::State(mut earlier)) = news {
                    earlier.take_back_shapes(given);
                    state = state.after(earlier);
                }
                if let Some(shape) = shape
                    && given.get(shape.id).is_none()
                {
                    given.remember(shape.id, ());
                    state.shapes.push(shape.clone());
                }
                News::State(state)
            });
        }
    }
}

#[cfg(test)]
mod tests;
