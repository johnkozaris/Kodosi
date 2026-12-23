mod capture;
mod control;
mod downloads;
mod prompts;
mod size;
mod tabs;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::Bytes;
use stream::{
    Flow, HOPELESS, Size, Viewing,
    pipe::{self, Place, Room, Step, Steps},
    viewer::{self, Receipt},
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
};

use crate::{
    Error, Privacy,
    driver::{self, Driver},
    engine::Engine,
    host::Blocker,
    input,
    link::{EngineTab, ToEngine},
    message::{Motion, State, ToWindow, Viewer},
};

use capture::{Front, Layer, RETRY_CAPTURE};
use control::{Actor, Control, Copied};
pub(crate) use prompts::Dialogs;
use prompts::{OpenMenu, Waiting};

type News = pipe::News<State, Motion>;

const STEPS: usize = 1024;
const TICK: Duration = Duration::from_millis(100);
const SLEEP_AFTER: Duration = Duration::from_mins(10);
const MOST_TEXT: usize = 1024 * 1024;
const MOST_LINE: usize = 1024;
const MOST_ADDRESS: usize = 8 * 1024;
pub(crate) const FIRST_SIZE: Size = Size {
    width: 1280,
    height: 720,
    scale: 1.0,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEnd {
    Closed,
    LastTab,
    Restart,
    Disconnected,
}

#[derive(Clone)]
pub struct Window {
    driver: Arc<Driver>,
    live: Steps<Live>,
    state: watch::Receiver<State>,
    ended: watch::Receiver<Option<WindowEnd>>,
    used: watch::Receiver<Option<Instant>>,
    watched: watch::Receiver<bool>,
}

impl Window {
    pub async fn watch(&self, viewer: Viewer) -> Result<Pipe, Error> {
        let (pipe, place) = pipe::Pipe::new(viewer, self.live.clone());
        if self.live.tell(move |live| live.join(place)).await {
            Ok(Pipe(pipe))
        } else {
            Err(Error::Stopped)
        }
    }

    pub async fn page_file(&self, path: PathBuf) -> Option<String> {
        self.live.ask(move |live| live.offer(path)).await?
    }

    /// Answers the question of the shown page without a driver, which cannot join a page that waits for an answer.
    pub async fn answer_dialog(&self, id: String, accept: bool, text: Option<String>) -> bool {
        Dialogs::new(&self.live, &self.state)
            .answer(id, accept, text)
            .await
    }

    pub fn driver(&self) -> &Driver {
        &self.driver
    }

    pub fn state(&self) -> watch::Receiver<State> {
        self.state.clone()
    }

    pub fn is_open(&self) -> bool {
        self.end_reason().is_none()
    }

    pub fn end_reason(&self) -> Option<WindowEnd> {
        *self.ended.borrow()
    }

    pub async fn closed(&self) -> WindowEnd {
        let mut ended = self.ended.clone();
        ended
            .wait_for(Option::is_some)
            .await
            .ok()
            .and_then(|reason| *reason)
            .unwrap_or(WindowEnd::Disconnected)
    }

    pub fn same_window(&self, other: &Self) -> bool {
        self.live.same(&other.live)
    }

    pub fn is_watched(&self) -> bool {
        *self.watched.borrow()
    }

    pub fn watched(&self) -> watch::Receiver<bool> {
        self.watched.clone()
    }

    pub fn used(&self) -> watch::Receiver<Option<Instant>> {
        self.used.clone()
    }

    pub fn used_at(&self) -> Option<Instant> {
        *self.used.borrow()
    }

    pub async fn driven(&self, acting: bool) {
        self.live.ask(move |live| live.driven(acting)).await;
    }

    pub async fn close(&self) {
        self.end(WindowEnd::Closed).await;
    }

    pub(crate) async fn restart(&self) {
        self.end(WindowEnd::Restart).await;
        // The privacy change stops the old engine after all its windows retire.
        self.closed().await;
    }

    async fn end(&self, reason: WindowEnd) {
        self.live.tell(move |live| live.over = Some(reason)).await;
    }
}

pub struct Pipe(pipe::Pipe<Live>);

impl Pipe {
    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let said = viewer::from_json(message).ok_or(Error::Malformed)?;
        self.0.send(said).await.then_some(()).ok_or(Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        self.0.receive().await
    }
}

pub(crate) fn open(
    engine: Arc<Engine>,
    address: &str,
    folder: PathBuf,
    blocker: Arc<Blocker>,
) -> Result<Window, Error> {
    let driver = driver::Listener::bind()?;
    let (live, steps) = Steps::new(STEPS);
    let mut privacy = blocker.watch();
    let choice = privacy.borrow_and_update().clone();
    engine.command(choice.command());
    let id = engine.open_window(address, FIRST_SIZE, live.clone());
    let (published, state) = watch::channel(State {
        width: FIRST_SIZE.width,
        height: FIRST_SIZE.height,
        adblock: choice.state_for(Some(address)),
        ..State::default()
    });
    let (end, ended) = watch::channel(None);
    let (used_in, used) = watch::channel(None);
    let (watched_in, watched) = watch::channel(false);
    let dialogs = Dialogs::new(&live, &state);
    let driver = driver.serve(Arc::clone(&engine), id, ended.clone(), dialogs);
    let window = Window {
        driver: Arc::new(driver),
        live,
        state,
        ended,
        used,
        watched,
    };
    let live = Live::new(engine, id, folder, published, used_in, blocker, privacy);
    tokio::spawn(async move {
        end.send_replace(Some(live.run(steps, watched_in).await));
    });
    Ok(window)
}

struct Seat {
    place: Place<State, Motion>,
    size: Option<Size>,
    watching: Option<Watching>,
    viewing: Viewing,
    still_since: Option<Instant>,
    listener: Option<(u32, Instant)>,
}

impl Seat {
    fn hosts_layer(&self) -> bool {
        self.watching == Some(Watching::Layer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watching {
    Video,
    Layer,
}

/// One browser window, its tabs, and who watches and uses it.
pub(crate) struct Live {
    engine: Arc<Engine>,
    id: i64,
    folder: PathBuf,
    over: Option<WindowEnd>,
    /// What takes time and comes back as a step.
    work: JoinSet<Step<Self>>,
    flow: Flow,
    seats: HashMap<String, Seat>,
    state: State,
    published: watch::Sender<State>,
    used: watch::Sender<Option<Instant>>,
    dirty: bool,
    moved: HashSet<String>,
    next_motion: Instant,
    size: Size,
    /// The tabs of this window. The one in front has a selection.
    tabs: Vec<EngineTab>,
    capturing: Option<Front>,
    capture_failed_at: Option<Instant>,
    layering: Option<Front>,
    layer: Layer,
    layer_revision: u32,
    next_sound: u32,
    sound: Option<u32>,
    used_at: Instant,
    control: Option<Control>,
    device: input::Device,
    actor: Actor,
    answering: bool,
    copied: Option<Copied>,
    icons: BTreeMap<String, String>,
    new_icons: BTreeMap<String, String>,
    open_menu: Option<OpenMenu>,
    chooser: Option<Waiting>,
    downloads: HashMap<String, usize>,
    may_download: bool,
    blocker: Arc<Blocker>,
    privacy: watch::Receiver<Privacy>,
}

impl Room for Live {
    type Said = ToWindow;
    type State = State;
    type Motion = Motion;

    fn place(&self, viewer: &str) -> Option<u64> {
        self.seats.get(viewer).map(|seat| seat.place.number)
    }

    fn said(&mut self, viewer: &str, said: ToWindow) {
        self.message(viewer, said);
    }

    fn left(&mut self, viewer: &str) {
        if let Some(left) = self.seats.remove(viewer) {
            self.flow.leave(viewer);
            self.update_capture();
            self.gone(&left);
            self.dirty = true;
        }
    }
}

impl Live {
    fn new(
        engine: Arc<Engine>,
        id: i64,
        folder: PathBuf,
        published: watch::Sender<State>,
        used: watch::Sender<Option<Instant>>,
        blocker: Arc<Blocker>,
        privacy: watch::Receiver<Privacy>,
    ) -> Self {
        let state = published.borrow().clone();
        let now = Instant::now();
        Self {
            flow: Flow::new(engine.encodable.clone()),
            engine,
            id,
            folder,
            over: None,
            work: JoinSet::new(),
            seats: HashMap::new(),
            state,
            published,
            used,
            dirty: false,
            moved: HashSet::new(),
            next_motion: now,
            size: FIRST_SIZE,
            tabs: Vec::new(),
            capturing: None,
            capture_failed_at: None,
            layering: None,
            layer: Layer::Coming,
            layer_revision: 0,
            next_sound: 0,
            sound: None,
            used_at: now,
            control: None,
            device: input::Device::default(),
            actor: Actor::Person,
            answering: false,
            copied: None,
            icons: BTreeMap::new(),
            new_icons: BTreeMap::new(),
            open_menu: None,
            chooser: None,
            downloads: HashMap::new(),
            may_download: true,
            blocker,
            privacy,
        }
    }

    async fn run(
        mut self,
        mut steps: mpsc::Receiver<Step<Self>>,
        watched: watch::Sender<bool>,
    ) -> WindowEnd {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut stopped = self.engine.stopped();
        let reason = loop {
            tokio::select! {
                Some(step) = steps.recv() => step(&mut self),
                Some(Ok(step)) = self.work.join_next() => step(&mut self),
                Ok(()) = self.privacy.changed() => self.block(),
                () = tokio::time::sleep_until(self.next_motion.into()), if !self.moved.is_empty() => {
                    self.publish_motion();
                }
                _ = tick.tick() => self.tick(),
                _ = stopped.wait_for(|stopped| *stopped) => break WindowEnd::Disconnected,
            }
            if let Some(reason) = self.over {
                break reason;
            }
            let window = self.id;
            let control = self.control.as_ref().map(|control| control.viewer.as_str());
            for command in self.flow.commands(control, Instant::now()) {
                self.engine.command(ToEngine::Encoder { window, command });
            }
            let now_watched = self.watched();
            watched
                .send_if_modified(|watched| std::mem::replace(watched, now_watched) != now_watched);
        };
        drop(steps);
        // A download that is on its way to the folder still gets there.
        self.work.detach_all();
        watched.send_replace(false);
        self.engine.command(ToEngine::Stop { window: self.id });
        self.engine
            .command(ToEngine::CloseWindow { window: self.id });
        self.engine.window_closed(self.id).await;
        reason
    }

    fn tick(&mut self) {
        self.send_navigation();
        let now = Instant::now();
        if self
            .capture_failed_at
            .take_if(|at| now.duration_since(*at) >= RETRY_CAPTURE)
            .is_some()
        {
            self.update_capture();
        }
        let mut gone = self.flow.tick(now);
        gone.extend(
            self.seats
                .iter()
                .filter(|(_, seat)| {
                    seat.still_since
                        .is_some_and(|since| now.duration_since(since) >= HOPELESS)
                })
                .map(|(viewer, _)| viewer.clone()),
        );
        for viewer in gone {
            self.left(&viewer);
        }
        if self.dirty {
            self.publish();
        }
        if !self.watched() && now.duration_since(self.used_at) >= SLEEP_AFTER {
            self.over = Some(WindowEnd::Closed);
        }
    }

    fn watched(&self) -> bool {
        !self.flow.is_empty() || self.seats.values().any(Seat::hosts_layer)
    }

    fn publish(&mut self) {
        self.dirty = false;
        self.moved.clear();
        self.published.send_replace(self.state.clone());
        let icons = std::mem::take(&mut self.new_icons);
        for seat in self.seats.values().filter(|seat| seat.watching.is_some()) {
            self.inform(seat, &icons);
        }
        self.copied = None;
    }

    fn inform(&self, seat: &Seat, icons: &BTreeMap<String, String>) {
        let mut state = self.state_for(seat);
        state.icons.clone_from(icons);
        seat.place.mailbox.put(|news| {
            News::State(match news {
                Some(News::State(earlier)) => state.after(earlier),
                _ => state,
            })
        });
    }

    fn state_for(&self, seat: &Seat) -> State {
        let viewer = &seat.place.viewer;
        let mut state = self.state.clone();
        if let (Layer::Shows(context), true) = (self.layer, seat.hosts_layer()) {
            state.layer = Some(context);
            if !cfg!(target_os = "macos") {
                state.layer_process = self.engine.process;
                state.layer_revision = Some(self.layer_revision);
            }
        }
        state
            .pointers
            .retain(|pointer| pointer.person != viewer.person);
        state.menu.take_if(|menu| menu.viewer != viewer.id);
        state.copied = self
            .copied
            .as_ref()
            .filter(|copied| copied.viewer == viewer.id)
            .map(|copied| copied.text.clone());
        state.chooser = self
            .chooser
            .as_ref()
            .filter(|waiting| self.in_control(&viewer.id) && seat.place.number == waiting.seat)
            .map(|waiting| waiting.chooser.clone());
        state
    }

    fn join(&mut self, place: Place<State, Motion>) {
        let viewer = place.viewer.id.clone();
        let seat = Seat {
            place,
            size: None,
            watching: None,
            viewing: Viewing::default(),
            still_since: None,
            listener: None,
        };
        if self.seats.insert(viewer.clone(), seat).is_some() {
            self.forget_pointer(&viewer);
            if self.in_control(&viewer) {
                self.interrupt_input();
                self.control = Some(Control::of(&viewer));
            }
            self.flow.leave(&viewer);
            self.update_capture();
            self.dirty = true;
        }
    }

    pub(crate) fn hear(&mut self, packet: &stream::sound::Packet, at: Instant) {
        if self.sound == Some(packet.stream) {
            for seat in self.seats.values() {
                if let Some((stream, since)) = seat.listener
                    && at > since
                {
                    seat.place.mailbox.hear(packet.for_listener(stream), at);
                }
            }
        }
    }

    pub(crate) fn shape(&mut self, shape: String) {
        self.state.shape = shape;
        self.publish();
    }

    fn message(&mut self, viewer: &str, message: ToWindow) {
        let now = Instant::now();
        match message {
            ToWindow::Watch {
                size,
                viewing,
                opened,
                layer,
                chooser,
            } => {
                let Some(seat) = self.seats.get_mut(viewer) else {
                    return;
                };
                // Android pauses the video watch while its document picker is
                // on top. A new pipe must prove which request it is resuming.
                let resumed = self.chooser.as_mut().is_some_and(|waiting| {
                    let resumes = chooser.as_ref() == Some(&waiting.chooser.id)
                        && seat.place.viewer.person == waiting.person
                        && seat.place.number != waiting.seat;
                    if resumes {
                        waiting.seat = seat.place.number;
                    }
                    resumes
                });
                let local = seat.place.viewer.local;
                let watching = if layer && local && self.layer != Layer::Missing {
                    Watching::Layer
                } else {
                    Watching::Video
                };
                let start_layer = watching == Watching::Layer && !seat.hosts_layer();
                seat.watching = Some(watching);
                seat.viewing = viewing.clone();
                let pictures = &seat.place.mailbox.pictures;
                let start_video = watching == Watching::Video
                    && self.flow.watch(viewer, viewing, pictures, local, now);
                if start_layer {
                    self.flow.leave(viewer);
                    pictures.retire();
                }
                if start_video || start_layer {
                    seat.still_since = None;
                }
                if resumed {
                    self.interrupt_input();
                    self.control = Some(Control::of(viewer));
                    self.dirty = true;
                }
                self.used_at = now;
                if opened {
                    self.flow.acted(now);
                    self.opened(viewer);
                }
                self.control.get_or_insert_with(|| Control::of(viewer));
                self.keep_size(viewer, size);
                self.update_capture();
                if start_layer {
                    self.engine.command(ToEngine::Still { window: self.id });
                }
                if let Some(seat) = self.seats.get(viewer) {
                    self.inform(seat, &self.icons);
                }
            }
            ToWindow::Listen { selection, stream } => {
                self.listen(viewer, selection, stream, now);
            }
            ToWindow::Receipt(receipt) => {
                let seat = self.seats.get_mut(viewer);
                let Some(seat) = seat.filter(|seat| seat.hosts_layer()) else {
                    return self.flow.receipt(viewer, receipt, now);
                };
                match receipt {
                    Receipt::Ack { .. } => seat.still_since = None,
                    Receipt::Keyframe => {
                        self.engine.command(ToEngine::Still { window: self.id });
                    }
                    _ => {}
                }
            }
            ToWindow::Size { size } => self.keep_size(viewer, size),
            ToWindow::Input { input } => {
                self.flow.acted(now);
                self.input(viewer, input);
            }
        }
    }
}

fn cut(text: &str, most: usize) -> String {
    text[..text.floor_char_boundary(most)].to_owned()
}

#[cfg(test)]
mod tests;
