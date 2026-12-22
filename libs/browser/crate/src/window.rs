mod capture;
mod control;
mod downloads;
mod mailbox;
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
    Decoder, Encoded, EncoderCommand, Flow, Format, HOPELESS, Pacer, Size, Viewing,
    pipe::Connection,
    viewer::{self},
};
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    Error,
    devtools::Answer,
    driver::{self, Driver},
    engine::Engine,
    host::{AdblockConfig, AdblockControl},
    input,
    link::{EncodedFrame, EngineTab, ToEngine},
    message::{MenuItem, State, ToWindow, Viewer},
};

use capture::{Feed, Layer, RETRY_CAPTURE};
use control::{Actor, Control, Copied};
use mailbox::{Mailbox, SOUND_LIFETIME};
pub(crate) use prompts::Dialogs;
use prompts::{OpenMenu, Waiting};

const EVENTS: usize = 1024;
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

pub(crate) enum Event {
    Join {
        viewer: Viewer,
        seat: u64,
        open: oneshot::Sender<()>,
        mailbox: Arc<Mailbox>,
    },
    Message {
        viewer: String,
        seat: u64,
        message: ToWindow,
    },
    Leave {
        viewer: String,
        seat: u64,
    },
    Driven {
        acting: bool,
        ready: oneshot::Sender<()>,
    },
    Close(WindowEnd),
    Frame(EncodedFrame),
    Sound(stream::sound::Packet, Instant),
    Still(Encoded),
    CaptureFailed,
    RefreshLayer,
    NoLayer,
    Answered,
    RefreshTabs,
    Tabs {
        tabs: Vec<EngineTab>,
        active: Option<i64>,
    },
    Shape(String),
    Menu {
        tab: i64,
        frame: i64,
        menu: u32,
        items: Vec<MenuItem>,
    },
    Context {
        tab: i64,
        selection: String,
        link: Option<String>,
    },
    Copied(String),
    Icon {
        tab: i64,
        png: String,
    },
    Chooser {
        session: String,
        node: i64,
        several: bool,
    },
    PageFile {
        path: PathBuf,
        reply: oneshot::Sender<Option<String>>,
    },
    AnswerDialog {
        id: String,
        accept: bool,
        text: Option<String>,
        reply: oneshot::Sender<bool>,
    },
    DownloadBegan {
        guid: String,
        name: String,
    },
    DownloadEnded {
        guid: String,
        done: bool,
    },
    Delivered {
        guid: String,
        path: Option<PathBuf>,
    },
}

impl Event {
    pub(crate) const fn ordered(&self) -> bool {
        matches!(
            self,
            Self::DownloadBegan { .. } | Self::DownloadEnded { .. }
        )
    }

    pub(crate) const fn must_arrive(&self) -> bool {
        matches!(
            self,
            Self::CaptureFailed | Self::RefreshLayer | Self::NoLayer
        )
    }
}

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
    events: mpsc::Sender<Event>,
    state: watch::Receiver<State>,
    ended: watch::Receiver<Option<WindowEnd>>,
    used: watch::Receiver<Option<Instant>>,
    watched: watch::Receiver<bool>,
}

impl Window {
    pub async fn watch(&self, viewer: Viewer) -> Result<Pipe, Error> {
        let (pipe, join) = Pipe::new(viewer, self.events.clone());
        self.events.send(join).await.map_err(|_| Error::Stopped)?;
        Ok(pipe)
    }

    pub async fn page_file(&self, path: PathBuf) -> Option<String> {
        let (reply, answer) = oneshot::channel();
        self.events
            .send(Event::PageFile { path, reply })
            .await
            .ok()?;
        answer.await.ok().flatten()
    }

    /// Answers the question of the shown page without a driver, which cannot join a page that waits for an answer.
    pub async fn answer_dialog(&self, id: String, accept: bool, text: Option<String>) -> bool {
        Dialogs::new(&self.events, &self.state)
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
        self.events.same_channel(&other.events)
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
        let (ready, heard) = oneshot::channel();
        if self
            .events
            .send(Event::Driven { acting, ready })
            .await
            .is_ok()
        {
            drop(heard.await);
        }
    }

    pub async fn close(&self) {
        drop(self.events.send(Event::Close(WindowEnd::Closed)).await);
    }

    pub(crate) async fn restart(&self) {
        drop(self.events.send(Event::Close(WindowEnd::Restart)).await);
        // The privacy change stops the old engine after all its windows retire.
        self.closed().await;
    }
}

pub struct Pipe {
    connection: Connection<Event>,
    mailbox: Arc<Mailbox>,
}

impl Pipe {
    fn new(viewer: Viewer, events: mpsc::Sender<Event>) -> (Self, Event) {
        let (connection, open) = Connection::new(&viewer, events, |viewer, seat| Event::Leave {
            viewer,
            seat,
        });
        let mailbox = Arc::default();
        let join = Event::Join {
            viewer,
            seat: connection.seat(),
            open,
            mailbox: Arc::clone(&mailbox),
        };
        (
            Self {
                connection,
                mailbox,
            },
            join,
        )
    }

    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        let message = viewer::from_json(message).ok_or(Error::Malformed)?;
        self.connection
            .send(|viewer, seat| Event::Message {
                viewer,
                seat,
                message,
            })
            .await
            .map_err(|_| Error::Stopped)
    }

    pub async fn receive(&mut self) -> Option<Bytes> {
        let mailbox = &self.mailbox;
        self.connection
            .receive(&mailbox.ready, || mailbox.next())
            .await
    }
}

pub(crate) fn open(
    engine: Arc<Engine>,
    address: &str,
    folder: PathBuf,
    adblock: Arc<AdblockControl>,
) -> Result<Window, Error> {
    let driver = driver::Listener::bind()?;
    let (events_in, events) = mpsc::channel(EVENTS);
    let id = engine.open_window(address, FIRST_SIZE, events_in.clone())?;
    let adblock_watch = adblock.watch();
    let initial_adblock = adblock_watch.borrow().state_for(Some(address));
    let (state_in, state) = watch::channel(State {
        width: FIRST_SIZE.width,
        height: FIRST_SIZE.height,
        adblock: initial_adblock,
        ..State::default()
    });
    let (end, ended) = watch::channel(None);
    let (used_in, used) = watch::channel(None);
    let (watched_in, watched) = watch::channel(false);
    let dialogs = Dialogs::new(&events_in, &state);
    let driver = Arc::new(driver.serve(Arc::clone(&engine), id, ended.clone(), dialogs));
    let window = Window {
        driver,
        events: events_in,
        state,
        ended,
        used,
        watched,
    };
    let stopped = engine.stopped();
    let live = Live::new(
        engine,
        id,
        folder,
        state_in,
        used_in,
        window.events.downgrade(),
        adblock,
        adblock_watch,
    );
    tokio::spawn(async move {
        end.send_replace(Some(live.run(events, stopped, watched_in).await));
    });
    Ok(window)
}

struct Seat {
    viewer: Viewer,
    number: u64,
    _open: oneshot::Sender<()>,
    mailbox: Arc<Mailbox>,
    size: Option<Size>,
    watching: Option<Watching>,
    decoders: Vec<Decoder>,
    anchors: bool,
    still_since: Option<Instant>,
    listener: Option<(u32, Instant)>,
}

impl Seat {
    fn hosts_layer(&self) -> bool {
        self.watching == Some(Watching::Layer)
    }

    fn viewing(&self) -> Viewing<'_> {
        Viewing {
            decoders: &self.decoders,
            anchors: self.anchors,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watching {
    Video,
    Layer,
}

struct Live {
    engine: Arc<Engine>,
    id: i64,
    folder: PathBuf,
    flow: Flow,
    pacer: Pacer,
    seats: HashMap<String, Seat>,
    state: State,
    published: watch::Sender<State>,
    used: watch::Sender<Option<Instant>>,
    dirty: bool,
    moved: HashSet<String>,
    next_motion: Instant,
    size: Size,
    reported: Vec<EngineTab>,
    active: Option<i64>,
    capturing: Feed,
    format: Format,
    retry_view: bool,
    retry_bitrate: bool,
    capture_failed_at: Option<Instant>,
    layering: Feed,
    layer: Layer,
    layer_revision: u32,
    next_sound: u32,
    sound: Option<u32>,
    sent_sound: Option<u32>,
    used_at: Instant,
    control: Option<Control>,
    device: input::Device,
    actor: Actor,
    answer: Option<Answer>,
    answering: bool,
    events: mpsc::WeakSender<Event>,
    copied: Option<Copied>,
    icons: BTreeMap<String, String>,
    new_icons: BTreeMap<String, String>,
    open_menu: Option<OpenMenu>,
    chooser: Option<Waiting>,
    downloads: HashMap<String, usize>,
    may_download: bool,
    adblock_control: Arc<AdblockControl>,
    adblock: watch::Receiver<AdblockConfig>,
}

impl Live {
    #[allow(clippy::too_many_arguments)]
    fn new(
        engine: Arc<Engine>,
        id: i64,
        folder: PathBuf,
        published: watch::Sender<State>,
        used: watch::Sender<Option<Instant>>,
        events: mpsc::WeakSender<Event>,
        adblock_control: Arc<AdblockControl>,
        adblock: watch::Receiver<AdblockConfig>,
    ) -> Self {
        let state = published.borrow().clone();
        let now = Instant::now();
        Self {
            engine,
            id,
            folder,
            flow: Flow::new(),
            pacer: Pacer::new(now),
            seats: HashMap::new(),
            state,
            published,
            used,
            dirty: false,
            moved: HashSet::new(),
            next_motion: now,
            size: FIRST_SIZE,
            reported: Vec::new(),
            active: None,
            capturing: Feed::Off,
            format: Format::default(),
            retry_view: false,
            retry_bitrate: false,
            capture_failed_at: None,
            layering: Feed::Off,
            layer: Layer::Coming,
            layer_revision: 0,
            next_sound: 0,
            sound: None,
            sent_sound: None,
            used_at: now,
            control: None,
            device: input::Device::default(),
            actor: Actor::Person,
            answer: None,
            answering: false,
            events,
            copied: None,
            icons: BTreeMap::new(),
            new_icons: BTreeMap::new(),
            open_menu: None,
            chooser: None,
            downloads: HashMap::new(),
            may_download: true,
            adblock_control,
            adblock,
        }
    }

    async fn run(
        mut self,
        mut events: mpsc::Receiver<Event>,
        mut stopped: watch::Receiver<bool>,
        watched: watch::Sender<bool>,
    ) -> WindowEnd {
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let stopped = async move { drop(stopped.wait_for(|done| *done).await) };
        tokio::pin!(stopped);
        let reason = loop {
            tokio::select! {
                event = events.recv() => {
                    let Some(event) = event else { break WindowEnd::Closed };
                    if let Event::Close(reason) = event {
                        break reason;
                    }
                    if self.handle(event).await {
                        break WindowEnd::LastTab;
                    }
                }
                Ok(()) = self.adblock.changed() => {
                    if self.sync_adblock() {
                        self.publish();
                    }
                }
                _ = async { tokio::time::sleep_until(self.next_motion.into()).await }, if !self.moved.is_empty() => {
                    self.publish_motion();
                }
                _ = tick.tick() => {
                    if self.tick() {
                        break WindowEnd::Closed;
                    }
                }
                () = &mut stopped => break WindowEnd::Disconnected,
            }
            let now_watched = self.watched();
            watched.send_if_modified(|current| {
                if *current == now_watched {
                    false
                } else {
                    *current = now_watched;
                    true
                }
            });
        };
        events.close();
        watched.send_replace(false);
        self.engine.command(ToEngine::Stop { window: self.id });
        self.engine
            .command(ToEngine::CloseWindow { window: self.id });
        self.engine.window_closed(self.id).await;
        reason
    }

    fn tick(&mut self) -> bool {
        self.send_navigation();
        let now = Instant::now();
        if std::mem::take(&mut self.retry_view) {
            self.follow();
            self.update_capture();
        }
        if self
            .capture_failed_at
            .is_some_and(|at| now.duration_since(at) >= RETRY_CAPTURE)
        {
            self.capture_failed_at = None;
            self.update_capture();
        }
        let control = self.control.as_ref().map(|control| control.viewer.as_str());
        if self.flow.steer(control, now).is_some() || self.retry_bitrate {
            self.send_bitrate();
        }
        if let Some(pace) = self.pacer.settle(now) {
            self.engine
                .command(self.encoder(EncoderCommand::Pace(pace)));
        }
        let mut hopeless = self.flow.hopeless(now);
        hopeless.extend(
            self.seats
                .iter()
                .filter(|(_, seat)| {
                    seat.still_since
                        .is_some_and(|since| now.duration_since(since) >= HOPELESS)
                })
                .map(|(viewer, _)| viewer.clone()),
        );
        if !hopeless.is_empty() {
            for viewer in hopeless {
                if let Some(left) = self.seats.remove(&viewer) {
                    self.gone(&left);
                }
            }
            self.update_capture();
            self.dirty = true;
        }
        self.flow.tell_unchanged(now);
        self.ask_if_needed(now);
        if self.flow.has_held()
            && let Some(slot) = self.engine.command_slot()
        {
            let marks = self.flow.held();
            slot.send(self.encoder(EncoderCommand::Held(marks)));
        }
        if self.dirty {
            self.publish();
        }
        !self.watched() && now.duration_since(self.used_at) >= SLEEP_AFTER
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
            let mut state = self.state_for(&seat.viewer, seat.hosts_layer());
            state.icons.clone_from(&icons);
            seat.mailbox.put(state);
        }
        self.copied = None;
    }

    fn welcome(&self, viewer: &str) {
        if let Some(seat) = self.seats.get(viewer) {
            let mut state = self.state_for(&seat.viewer, seat.hosts_layer());
            state.icons.clone_from(&self.icons);
            seat.mailbox.put(state);
        }
    }

    fn state_for(&self, viewer: &Viewer, layer: bool) -> State {
        let pressed = self.in_control(&viewer.id);
        let mut state = self.state.clone();
        if let (Layer::Shows(context), true) = (self.layer, layer) {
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
        if pressed
            && let Some(waiting) = &self.chooser
            && self
                .seats
                .get(&viewer.id)
                .is_some_and(|seat| seat.number == waiting.seat)
        {
            state.chooser = Some(waiting.chooser.clone());
        }
        state
    }

    async fn handle(&mut self, event: Event) -> bool {
        match event {
            Event::Join {
                viewer,
                seat,
                open,
                mailbox,
            } => {
                let replaced = self.seats.insert(
                    viewer.id.clone(),
                    Seat {
                        viewer,
                        number: seat,
                        _open: open,
                        mailbox,
                        size: None,
                        watching: None,
                        decoders: Vec::new(),
                        anchors: false,
                        still_since: None,
                        listener: None,
                    },
                );
                if let Some(left) = replaced {
                    self.forget_pointer(&left.viewer.id);
                    if self.in_control(&left.viewer.id) {
                        self.interrupt_input();
                        self.control = Some(Control::of(&left.viewer.id));
                    }
                    self.flow.leave(&left.viewer.id);
                    self.update_capture();
                    self.dirty = true;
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
                if self.sits(&viewer, seat)
                    && let Some(left) = self.seats.remove(&viewer)
                {
                    self.flow.leave(&viewer);
                    self.update_capture();
                    self.gone(&left);
                    self.dirty = true;
                }
            }
            Event::Answered => {
                self.answering = false;
                self.follow();
            }
            Event::Driven { acting, ready } => {
                self.driven(acting);
                let _ = ready.send(());
            }
            Event::Close(_) => {}
            Event::Frame(frame) => self.frame(frame),
            Event::Sound(packet, at) => {
                if self.sound == Some(packet.stream) && at.elapsed() <= SOUND_LIFETIME {
                    for seat in self.seats.values() {
                        if let Some((stream, since)) = seat.listener
                            && at > since
                        {
                            seat.mailbox.listen(packet.for_listener(stream), at);
                        }
                    }
                }
            }
            Event::Still(picture) => self.still(picture),
            Event::CaptureFailed => {
                self.stop_video();
                self.capturing = Feed::Off;
                self.capture_failed_at = Some(Instant::now());
            }
            Event::RefreshLayer => {
                if let Some((context, revision)) = self.engine.latest_layer(self.id) {
                    self.show_layer(context, revision);
                }
            }
            Event::NoLayer => self.take_video(),
            Event::RefreshTabs => {
                let tabs = self.engine.latest_tabs(self.id);
                let active = tabs
                    .iter()
                    .find(|tab| tab.selection.is_some())
                    .map(|tab| tab.id);
                return self.tabs(tabs, active);
            }
            Event::Tabs { tabs, active } => return self.tabs(tabs, active),
            Event::Shape(shape) => {
                self.state.shape = shape;
                self.publish();
            }
            Event::Menu {
                tab,
                frame,
                menu,
                items,
            } => {
                if self.active == Some(tab) && !self.switching() && self.state.dialog.is_none() {
                    self.open_list(tab, frame, menu, items);
                }
            }
            Event::Context {
                tab,
                selection,
                link,
            } => {
                if self.active == Some(tab) && !self.switching() && self.state.dialog.is_none() {
                    self.context_menu(&selection, link);
                }
            }
            Event::Copied(text) => self.copy(&text),
            Event::Icon { tab, png } => self.icon(tab, png),
            Event::Chooser {
                session,
                node,
                several,
            } => {
                self.open_chooser(session, node, several);
            }
            Event::PageFile { path, reply } => {
                let key = self
                    .chooser
                    .as_mut()
                    .and_then(|waiting| waiting.offer(path));
                drop(reply.send(key));
            }
            Event::AnswerDialog {
                id,
                accept,
                text,
                reply,
            } => drop(reply.send(self.answer_dialog(id, accept, text))),
            Event::DownloadBegan { guid, name } => self.download_began(guid, name),
            Event::DownloadEnded { guid, done } => self.download_ended(guid, done),
            Event::Delivered { guid, path } => self.delivered(&guid, path),
        }
        false
    }

    /// The seat belongs to the newest pipe of the viewer.
    fn sits(&self, viewer: &str, seat: u64) -> bool {
        let current = self.seats.get(viewer);
        current.is_some_and(|current| current.number == seat)
    }

    fn message(&mut self, viewer: &str, message: ToWindow) {
        let now = Instant::now();
        match message {
            ToWindow::Watch {
                size,
                decoders,
                anchors,
                opened,
                layer,
                chooser,
            } => {
                let Some(seat) = self.seats.get_mut(viewer) else {
                    return;
                };
                // Android pauses the video watch while its document picker is
                // on top. A new pipe must prove which request it is resuming.
                let resumed = if let Some(waiting) = &mut self.chooser
                    && chooser.as_ref() == Some(&waiting.chooser.id)
                    && seat.viewer.person == waiting.person
                    && seat.number != waiting.seat
                {
                    waiting.seat = seat.number;
                    true
                } else {
                    false
                };
                let local = seat.viewer.local;
                let watching = if layer && local && self.layer != Layer::Missing {
                    Watching::Layer
                } else {
                    Watching::Video
                };
                let start_layer = watching == Watching::Layer && !seat.hosts_layer();
                seat.watching = Some(watching);
                seat.decoders = decoders;
                seat.anchors = anchors;
                let pictures = &seat.mailbox.pictures;
                let start_video = watching == Watching::Video
                    && self
                        .flow
                        .watch(viewer, seat.viewing(), pictures, local, now);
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
                    self.raise_pace(now);
                    self.opened(viewer);
                }
                self.control.get_or_insert_with(|| Control::of(viewer));
                self.keep_size(viewer, size);
                self.update_capture();
                if start_video {
                    self.start_video(now);
                } else if start_layer {
                    self.engine.command(ToEngine::Still { window: self.id });
                }
                self.welcome(viewer);
            }
            ToWindow::Listen { selection, stream } => {
                self.listen(viewer, selection, stream, now);
            }
            ToWindow::Detail { tile } => self.flow.detail(viewer, tile, now),
            ToWindow::Ack { frame } => {
                if let Some(seat) = self.seats.get_mut(viewer).filter(|seat| seat.hosts_layer()) {
                    seat.still_since = None;
                } else {
                    self.flow.ack(viewer, frame, now);
                }
            }
            ToWindow::Rate { bitrate } => {
                let control = self.control.as_ref().map(|control| control.viewer.as_str());
                if self.flow.rate(viewer, bitrate, control, now).is_some() {
                    self.send_bitrate();
                }
            }
            ToWindow::Lost { frame } => {
                self.flow.lost(viewer, frame, now);
                self.ask_if_needed(now);
            }
            ToWindow::Keyframe if self.seats.get(viewer).is_some_and(Seat::hosts_layer) => {
                self.engine.command(ToEngine::Still { window: self.id });
            }
            ToWindow::Keyframe => {
                if let Some(ask) = self.flow.reset(viewer, now) {
                    self.ask(ask);
                }
            }
            ToWindow::Size { size } => self.keep_size(viewer, size),
            ToWindow::Input { input } => {
                self.raise_pace(now);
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
