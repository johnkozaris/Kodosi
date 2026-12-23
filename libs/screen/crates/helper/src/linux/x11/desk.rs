use std::{
    collections::HashMap,
    os::fd::{AsFd as _, OwnedFd},
    sync::Arc,
    thread::JoinHandle,
};

use rustix::event::{EventfdFlags, PollFd, PollFlags};
use screen::link::{Window as Source, WindowId};
use stream::viewer::{Input, MouseButton};
use tokio::sync::{mpsc, oneshot};
use x11rb::{
    CURRENT_TIME,
    connection::Connection as _,
    protocol::{
        Event as Happened,
        randr::{self, ConnectionExt as _},
        xinput::KeyEventFlags,
        xproto::{self, ConnectionExt as _, Mapping, Window},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};
use xkeysym::Keysym;

use super::{Monitor, Server, keyboard::Keyboard, keys, problem, selection::Selection, window};
use crate::{
    common::MESSAGES,
    desktop::Event,
    linux::{
        away::Presence,
        hand::{Hand, Pending, placed},
        typing::{Hands, Held, Stroke},
    },
    touch,
};

const WHEEL_STEP: f64 = 100.0;
const MOST_NOTCHES: f64 = 20.0;
const WHEEL_UP: u8 = 4;
const WHEEL_DOWN: u8 = 5;
const WHEEL_LEFT: u8 = 6;
const WHEEL_RIGHT: u8 = 7;

type Step = Box<dyn FnOnce(&mut Desked) + Send>;

/// The way to the thread that has the connection to the X server.
pub(super) struct Desk {
    steps: mpsc::Sender<Step>,
    wake: Arc<OwnedFd>,
    thread: Option<JoinHandle<()>>,
    pub(super) takes_input: bool,
}

impl Desk {
    pub(super) async fn open(
        server: Server,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
        presence: Option<Presence>,
    ) -> Result<Self, String> {
        let wake = rustix::event::eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map_err(|error| error.to_string())?;
        let wake = Arc::new(wake);
        let (steps, mut taken) = mpsc::channel(MESSAGES);
        let (ready, opened) = oneshot::channel();
        let woken = Arc::clone(&wake);
        let thread = std::thread::Builder::new()
            .name("kodosi-screen-desk".to_owned())
            .spawn(
                move || match Desked::open(server, events.clone(), hand, presence) {
                    Ok(mut desked) => {
                        drop(ready.send(Ok(desked.takes_input)));
                        desked.run(&mut taken, &woken);
                        desked.end();
                        drop(events.send(Event::Gone(None)));
                    }
                    Err(problem) => drop(ready.send(Err(problem))),
                },
            )
            .map_err(|error| error.to_string())?;
        let takes_input = opened
            .await
            .unwrap_or_else(|_| Err("the X server did not answer".to_owned()))?;
        Ok(Self {
            steps,
            wake,
            thread: Some(thread),
            takes_input,
        })
    }

    pub(super) async fn tell(&self, step: impl FnOnce(&mut Desked) + Send + 'static) {
        if self.steps.send(Box::new(step)).await.is_ok() {
            wake(&self.wake);
        }
    }

    pub(super) async fn ask<R: Send + 'static>(
        &self,
        step: impl FnOnce(&mut Desked) -> R + Send + 'static,
    ) -> Option<R> {
        let (reply, answer) = oneshot::channel();
        self.tell(move |desk| drop(reply.send(step(desk)))).await;
        answer.await.ok()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        drop(std::mem::replace(&mut self.steps, mpsc::channel(1).0));
        wake(&self.wake);
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn wake(fd: &OwnedFd) {
    let _ = rustix::io::write(fd, &1_u64.to_ne_bytes());
}

fn pixel((x, y): (f64, f64)) -> (i16, i16) {
    let whole = |at: f64| at.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16;
    (whole(x), whole(y))
}

struct Directed {
    target: WindowId,
    /// Someone holds the window, instead of only looking at it.
    held: bool,
}

pub(super) struct Desked {
    x: RustConnection,
    takes_input: bool,
    root: Window,
    keyboard: Keyboard,
    clipboard: Selection,
    windows: Option<window::Catalog>,
    directed: Option<Directed>,
    events: mpsc::UnboundedSender<Event>,
    hand: Arc<Hand>,
    injected: HashMap<u16, bool>,
    held: Held,
    at: Option<(i16, i16)>,
    wheel: (f64, f64),
}

impl Desked {
    fn open(
        server: Server,
        events: mpsc::UnboundedSender<Event>,
        hand: Arc<Hand>,
        presence: Option<Presence>,
    ) -> Result<Self, String> {
        let (x, screen) = server
            .connect()
            .map_err(|unreached| unreached.report(&events))?;
        let root = x
            .setup()
            .roots
            .get(screen)
            .ok_or("the X server has no such screen")?
            .root;
        let clipboard = Selection::open(&x, root, events.clone(), presence)?;
        if x.randr_query_version(1, 5)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some()
        {
            drop(x.randr_select_input(root, randr::NotifyMask::SCREEN_CHANGE));
        }
        let takes_input = x
            .xtest_get_version(2, 2)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .is_some();
        let keyboard = Keyboard::read(&x)?;
        let windows = window::Catalog::open(&x, root);
        x.flush().map_err(problem)?;
        Ok(Self {
            x,
            takes_input,
            root,
            keyboard,
            clipboard,
            windows,
            directed: None,
            events,
            hand,
            injected: HashMap::new(),
            held: Held::default(),
            at: None,
            wheel: (0.0, 0.0),
        })
    }

    fn read_events(&mut self) -> Option<bool> {
        let mut read = false;
        while let Some(event) = self.x.poll_for_event().ok()? {
            self.happened(&event);
            read = true;
        }
        Some(read)
    }

    fn run(&mut self, taken: &mut mpsc::Receiver<Step>, wake: &OwnedFd) {
        while let Some(mut busy) = self.read_events() {
            loop {
                match taken.try_recv() {
                    Ok(step) => {
                        busy = true;
                        step(self);
                    }
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => return,
                }
            }
            if self.x.flush().is_err() {
                return;
            }
            // Waiting for a reply can queue events inside x11rb, where `poll` does not see them.
            if busy {
                continue;
            }
            let mut fds = [
                PollFd::new(self.x.stream(), PollFlags::IN),
                PollFd::new(wake, PollFlags::IN),
            ];
            match rustix::event::poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => return,
            }
            let mut woken = [0; 8];
            let _ = rustix::io::read(wake.as_fd(), &mut woken);
        }
    }

    fn end(&mut self) {
        self.clipboard.cancel(&self.x);
        self.release();
        self.keyboard.give_back(&self.x);
        drop(self.x.flush());
    }

    /// Hears the person at the computer over this window.
    pub(super) fn direct(&mut self, target: Option<WindowId>, held: bool) -> Option<()> {
        self.release();
        self.at = None;
        self.injected.clear();
        let earlier = self.directed.take();
        if let Some(target) = target {
            let windows = self.windows.as_ref()?;
            windows.current(&self.x, target)?;
            windows.listen(&self.x, !held)?;
            self.directed = Some(Directed { target, held });
        } else if earlier.is_some() {
            self.windows.as_ref()?.unlisten(&self.x)?;
        }
        self.x.get_input_focus().ok()?.reply().ok().map(drop)
    }

    pub(super) fn is_held(&self, target: WindowId) -> bool {
        let directed = self.directed.as_ref();
        directed.is_some_and(|directed| directed.held && directed.target == target)
    }

    pub(super) fn raise(&self, window: WindowId) -> Option<()> {
        self.windows.as_ref()?.activate(&self.x, window)
    }

    pub(super) fn windows(&mut self) -> Vec<Source> {
        let windows = self.windows.as_mut();
        windows.map_or_else(Vec::new, |windows| windows.list(&self.x))
    }

    pub(super) fn follow_copies(&mut self, reading: Option<u64>) {
        self.clipboard.follow(&self.x, reading);
    }

    // Some apps ignore events that another program sends them (XSendEvent): a terminal always,
    // GTK while another window covers it. So the X server makes real input, which goes to
    // whatever is on top, or has the focus.
    pub(super) fn reach(&self, target: WindowId, input: &Input) -> Option<Option<(f64, f64)>> {
        let windows = self.windows.as_ref()?;
        let bounds = windows.current(&self.x, target)?;
        let Some(at) = placed(input, bounds.origin()) else {
            return window::focused(&self.x, target).then_some(None);
        };
        (bounds.holds(at) && windows.under(&self.x, target, pixel(at))).then_some(Some(at))
    }

    fn lost(&mut self, window: Window) {
        if !self.windows.as_mut().is_some_and(|w| w.forget(window)) {
            return;
        }
        let native = u64::from(window);
        if self.is_directed_at(native) {
            self.direct(None, false);
        }
        drop(self.events.send(Event::Closed(native)));
    }

    fn is_directed_at(&self, native: u64) -> bool {
        let directed = self.directed.as_ref();
        directed.is_some_and(|directed| directed.target.native == native)
    }

    /// The person at the computer pressed something, or moved the pointer.
    fn touched(&mut self, device: u16, pressed: Option<bool>) {
        let Some(Directed { target, held }) = self.directed else {
            return;
        };
        if pressed.is_none() && (held || touch::busy())
            || *self
                .injected
                .entry(device)
                .or_insert_with(|| window::injected(&self.x, device))
        {
            return;
        }
        if held {
            touch::touched();
        }
        let inside = if pressed == Some(true) {
            window::focused(&self.x, target)
        } else {
            window::pointed(&self.x, target)
        };
        if !inside {
            return;
        }
        self.release();
        if held {
            drop(self.events.send(Event::Interrupted));
        } else {
            touch::touched();
        }
    }

    fn happened(&mut self, happened: &Happened) {
        match happened {
            Happened::DestroyNotify(event) => self.lost(event.window),
            Happened::UnmapNotify(event) => self.lost(event.window),
            Happened::ConfigureNotify(event) if self.is_directed_at(event.window.into()) => {
                drop(self.events.send(Event::Changed));
            }
            Happened::XinputHierarchy(_) | Happened::XinputDeviceChanged(_) => {
                self.injected.clear()
            }
            Happened::XinputRawKeyPress(event) => {
                if !event.flags.contains(KeyEventFlags::KEY_REPEAT) {
                    self.touched(event.sourceid, Some(true));
                }
            }
            Happened::XinputRawButtonPress(event) => self.touched(event.sourceid, Some(false)),
            Happened::XinputRawMotion(event) => self.touched(event.sourceid, None),
            Happened::MappingNotify(changed)
                if changed.request == Mapping::KEYBOARD || changed.request == Mapping::MODIFIER =>
            {
                self.keyboard.reread(&self.x);
            }
            Happened::RandrScreenChangeNotify(_) => drop(self.events.send(Event::Changed)),
            other => self.clipboard.happened(&self.x, other),
        }
    }

    pub(super) fn monitors(&self) -> Vec<Monitor> {
        let listed = self
            .x
            .randr_get_monitors(self.root, true)
            .ok()
            .and_then(|asked| asked.reply().ok())
            .map_or_else(Vec::new, |reply| reply.monitors);
        let mut monitors: Vec<(bool, Monitor)> = listed
            .into_iter()
            .filter(|monitor| monitor.width > 0 && monitor.height > 0)
            .map(|monitor| {
                (
                    monitor.primary,
                    Monitor {
                        x: monitor.x,
                        y: monitor.y,
                        width: monitor.width,
                        height: monitor.height,
                    },
                )
            })
            .collect();
        monitors.sort_by_key(|(primary, _)| !primary);
        if monitors.is_empty()
            && let Some(geometry) = self
                .x
                .get_geometry(self.root)
                .ok()
                .and_then(|asked| asked.reply().ok())
        {
            monitors.push((
                true,
                Monitor {
                    x: 0,
                    y: 0,
                    width: geometry.width,
                    height: geometry.height,
                },
            ));
        }
        monitors.into_iter().map(|(_, monitor)| monitor).collect()
    }

    pub(super) fn put(&mut self, text: String) -> bool {
        self.clipboard.put(&self.x, text)
    }

    /// Says whether the input was played.
    pub(super) fn take(&mut self, pending: &Pending) -> bool {
        if !pending.current() {
            return false;
        }
        if let Input::Text { text } = &pending.input {
            self.type_text(text, || pending.current());
        } else {
            self.play(&pending.input, pending.at);
        }
        true
    }

    fn type_text(&mut self, text: &str, goes_on: impl Fn() -> bool) {
        let mut characters = text.chars().peekable();
        while let Some(character) = characters.next()
            && goes_on()
        {
            let keysym = match character {
                '\r' if characters.peek() == Some(&'\n') => continue,
                '\n' | '\r' => Keysym::Return,
                '\t' => Keysym::Tab,
                character => Keysym::from_char(character),
            };
            let stroke = self.keyboard.find(keysym);
            if let Some(stroke) = stroke.or_else(|| self.keyboard.lend(&self.x, keysym)) {
                self.strike(stroke);
            }
        }
    }

    fn fake(&self, kind: u8, detail: u8, at: (i16, i16)) {
        let time = CURRENT_TIME;
        drop(
            self.x
                .xtest_fake_input(kind, detail, time, self.root, at.0, at.1, 0),
        );
    }

    fn press_button(&self, number: u8, down: bool) {
        let kind = if down {
            xproto::BUTTON_PRESS_EVENT
        } else {
            xproto::BUTTON_RELEASE_EVENT
        };
        self.fake(kind, number, (0, 0));
    }

    pub(super) fn release(&mut self) {
        self.let_go();
        self.wheel = (0.0, 0.0);
    }
}

impl Hands for Desked {
    fn held(&mut self) -> &mut Held {
        &mut self.held
    }

    fn press(&self, key: u32, down: bool) {
        let kind = if down {
            xproto::KEY_PRESS_EVENT
        } else {
            xproto::KEY_RELEASE_EVENT
        };
        if let Ok(key) = u8::try_from(key) {
            self.fake(kind, key, (0, 0));
        }
    }

    fn click(&self, button: MouseButton, down: bool) {
        match button {
            MouseButton::Left => self.press_button(1, down),
            MouseButton::Middle => self.press_button(2, down),
            MouseButton::Right => self.press_button(3, down),
            MouseButton::None => {}
        }
    }

    fn point(&mut self, at: (f64, f64)) {
        let at = pixel(at);
        let place = (f64::from(at.0), f64::from(at.1));
        // Window capture does not observe the desktop pointer. Only display
        // capture can confirm that the pointer is still where we left it.
        if self.directed.is_none() && self.at == Some(at) && self.hand.showed(place) {
            return;
        }
        self.fake(xproto::MOTION_NOTIFY_EVENT, 0, at);
        self.at = Some(at);
        self.hand.put(place);
    }

    fn scroll(&mut self, across: f64, down: f64) {
        self.wheel.0 += across;
        self.wheel.1 += down;
        let notches = [
            (notches(&mut self.wheel.1), WHEEL_UP, WHEEL_DOWN),
            (notches(&mut self.wheel.0), WHEEL_LEFT, WHEEL_RIGHT),
        ];
        for (notches, back, forth) in notches {
            let button = if notches > 0 { forth } else { back };
            for _ in 0..notches.unsigned_abs() {
                self.press_button(button, true);
                self.press_button(button, false);
            }
        }
    }

    fn named(&self, code: &str) -> Option<u32> {
        self.keyboard.key(keys::keysym(code)?)
    }

    fn writing(&self, character: char) -> Option<Stroke> {
        self.keyboard.find(Keysym::from_char(character))
    }

    fn third(&self) -> Option<u32> {
        self.keyboard.third()
    }

    fn write(&mut self, text: &str) -> bool {
        self.type_text(text, || true);
        true
    }
}

fn notches(pixels: &mut f64) -> i32 {
    let taken = (*pixels / WHEEL_STEP).trunc();
    if taken.abs() > MOST_NOTCHES {
        *pixels = 0.0;
        return MOST_NOTCHES.copysign(taken) as i32;
    }
    *pixels = taken.mul_add(-WHEEL_STEP, *pixels);
    taken as i32
}
