use std::{
    io,
    os::{
        fd::{AsFd as _, OwnedFd},
        unix::net::UnixStream,
    },
    sync::Arc,
};

use futures_util::StreamExt as _;
use reis::{
    ei,
    event::{Connection, Device, DeviceCapability, EiEvent},
};
use stream::viewer::{Input, MouseButton};
use tokio::{io::Interest, sync::mpsc};

use super::{
    hand::{Hand, Pending},
    keymap::Keymap,
    typing::{Hands, Held, Stroke},
    wayland::Steps,
};
use crate::{common::MESSAGES, keys};

const LEFT_BUTTON: u32 = 0x110;
const RIGHT_BUTTON: u32 = 0x111;
const MIDDLE_BUTTON: u32 = 0x112;
// ei_text.utf8 counts the terminating NUL in its 255-byte limit.
const TEXT_BYTES: usize = 254;

/// The way to the worker that plays input over libei. Without input it lets go of everything.
pub(super) struct Player {
    orders: mpsc::Sender<Option<Pending>>,
    task: tokio::task::JoinHandle<()>,
}

impl Player {
    pub(super) fn start(eis: OwnedFd, hand: Arc<Hand>, desktop: Steps) -> Self {
        let (orders, taken) = mpsc::channel(MESSAGES);
        Self {
            orders,
            task: tokio::task::spawn_local(run(eis, taken, hand, desktop)),
        }
    }

    pub(super) async fn play(&self, pending: Pending) {
        drop(self.orders.send(Some(pending)).await);
    }

    pub(super) async fn let_go(&self) {
        drop(self.orders.send(None).await);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn run(
    eis: OwnedFd,
    mut taken: mpsc::Receiver<Option<Pending>>,
    hand: Arc<Hand>,
    desktop: Steps,
) {
    let Ok(context) = ei::Context::new(UnixStream::from(eis)) else {
        return;
    };
    let Ok((connection, mut events)) = context
        .handshake_tokio("Kodosi", ei::handshake::ContextType::Sender)
        .await
    else {
        return;
    };
    let Ok(socket) = context
        .as_fd()
        .try_clone_to_owned()
        .and_then(|socket| tokio::net::UnixStream::from_std(UnixStream::from(socket)))
    else {
        return;
    };
    let mut hands = Played::new(connection, hand, desktop);
    loop {
        tokio::select! {
            event = events.next() => match event {
                Some(Ok(event)) => hands.hear(event),
                _ => return,
            },
            order = taken.recv() => match order {
                Some(Some(pending)) => {
                    if !pending.current(&hands.hand) { continue; }
                    if !hands.take(pending, &socket).await { return; }
                }
                Some(None) => {
                    hands.let_go();
                    hands.at = None;
                }
                None => return,
            },
        }
        if !sent(&hands.connection, &socket).await {
            return;
        }
    }
}

async fn sent(connection: &Connection, socket: &tokio::net::UnixStream) -> bool {
    loop {
        if socket.writable().await.is_err() {
            return false;
        }
        match socket.try_io(Interest::WRITABLE, || Ok(connection.flush()?)) {
            Ok(()) => return true,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            Err(_) => return false,
        }
    }
}

struct Played {
    connection: Connection,
    hand: Arc<Hand>,
    desktop: Steps,
    sequence: u32,
    devices: Vec<Device>,
    keymap: Option<Keymap>,
    at: Option<(f32, f32)>,
    held: Held,
}

impl Played {
    fn new(connection: Connection, hand: Arc<Hand>, desktop: Steps) -> Self {
        Self {
            connection,
            hand,
            desktop,
            sequence: 0,
            devices: Vec::new(),
            keymap: None,
            at: None,
            held: Held::default(),
        }
    }

    fn hear(&mut self, event: EiEvent) {
        match event {
            EiEvent::SeatAdded(added) => added.seat.bind_capabilities(
                DeviceCapability::Pointer
                    | DeviceCapability::PointerAbsolute
                    | DeviceCapability::Button
                    | DeviceCapability::Scroll
                    | DeviceCapability::Keyboard
                    | DeviceCapability::Text,
            ),
            EiEvent::DeviceAdded(added) => {
                if let Some(keymap) = added.device.keymap()
                    && let Some(keymap) = Keymap::read(&keymap.fd, keymap.size)
                {
                    self.keymap = Some(keymap);
                }
                if added
                    .device
                    .has_capability(DeviceCapability::PointerAbsolute)
                {
                    let placed = added.device.regions().iter().map(Placed::of).collect();
                    drop(
                        self.desktop
                            .send(Box::new(|desktop| desktop.placed(placed))),
                    );
                }
            }
            EiEvent::DeviceResumed(resumed) => {
                resumed
                    .device
                    .device()
                    .start_emulating(resumed.serial, self.sequence);
                self.sequence = self.sequence.wrapping_add(1);
                self.devices.push(resumed.device);
            }
            EiEvent::DevicePaused(paused) => {
                self.devices.retain(|device| *device != paused.device);
            }
            EiEvent::DeviceRemoved(removed) => {
                self.devices.retain(|device| *device != removed.device);
            }
            EiEvent::KeyboardModifiers(modifiers) => {
                if let Some(keymap) = &mut self.keymap {
                    keymap.follow(modifiers.group);
                }
            }
            _ => {}
        }
    }

    /// Says whether the line to the desktop is still there.
    async fn take(&mut self, pending: Pending, socket: &tokio::net::UnixStream) -> bool {
        let Input::Text { text } = &pending.input else {
            self.play(&pending.input, pending.at);
            return true;
        };
        // A long insertion must not keep the session from processing Stop.
        for part in text_parts(text) {
            if !pending.current(&self.hand) {
                break;
            }
            self.write(part);
            if !sent(&self.connection, socket).await {
                return false;
            }
        }
        true
    }

    fn device(&self, capability: DeviceCapability) -> Option<&Device> {
        self.devices
            .iter()
            .find(|device| device.has_capability(capability))
    }

    fn frame(&self, device: &Device) {
        device.device().frame(self.connection.serial(), now());
    }
}

impl Hands for Played {
    fn held(&mut self) -> &mut Held {
        &mut self.held
    }

    fn press(&self, key: u32, down: bool) {
        let Some(device) = self.device(DeviceCapability::Keyboard) else {
            return;
        };
        if let Some(keyboard) = device.interface::<ei::Keyboard>() {
            let state = if down {
                ei::keyboard::KeyState::Press
            } else {
                ei::keyboard::KeyState::Released
            };
            keyboard.key(key, state);
            self.frame(device);
        }
    }

    fn click(&self, button: MouseButton, down: bool) {
        let code = match button {
            MouseButton::Left => LEFT_BUTTON,
            MouseButton::Right => RIGHT_BUTTON,
            MouseButton::Middle => MIDDLE_BUTTON,
            MouseButton::None => return,
        };
        let Some(device) = self.device(DeviceCapability::Button) else {
            return;
        };
        if let Some(buttons) = device.interface::<ei::Button>() {
            let state = if down {
                ei::button::ButtonState::Press
            } else {
                ei::button::ButtonState::Released
            };
            buttons.button(code, state);
            self.frame(device);
        }
    }

    fn point(&mut self, (x, y): (f64, f64)) {
        let at = (x as f32, y as f32);
        if self.at == Some(at) && self.hand.showed((x, y)) {
            return;
        }
        let pointers = || {
            self.devices
                .iter()
                .filter(|device| device.has_capability(DeviceCapability::PointerAbsolute))
        };
        let Some(device) = pointers()
            .find(|device| device.regions().iter().any(|region| holds(region, x, y)))
            .or_else(|| pointers().next())
        else {
            return;
        };
        if let Some(pointer) = device.interface::<ei::PointerAbsolute>() {
            pointer.motion_absolute(at.0, at.1);
            self.frame(device);
            self.at = Some(at);
            self.hand.put((x, y));
        }
    }

    fn scroll(&mut self, across: f64, down: f64) {
        let Some(device) = self.device(DeviceCapability::Scroll) else {
            return;
        };
        if let Some(scroll) = device.interface::<ei::Scroll>() {
            scroll.scroll(across as f32, down as f32);
            self.frame(device);
        }
    }

    fn named(&self, code: &str) -> Option<u32> {
        keys::key(code).map(u32::from)
    }

    fn writing(&self, character: char) -> Option<Stroke> {
        self.keymap.as_ref()?.stroke(character)
    }

    fn third(&self) -> Option<u32> {
        self.keymap.as_ref()?.third_level()
    }

    fn write(&mut self, text: &str) -> bool {
        let strokes: Vec<_> = text.chars().map(|at| self.writing(at)).collect();
        if strokes.iter().any(Option::is_none)
            && let Some(writer) = self.device(DeviceCapability::Text)
            && let Some(text_input) = writer.interface::<ei::Text>()
        {
            for part in text_parts(text) {
                text_input.utf8(part);
                self.frame(writer);
            }
            return true;
        }
        // Without direct text, a character that the layout lacks is left out, and its neighbours are not.
        let mut wrote = false;
        for stroke in strokes.into_iter().flatten() {
            self.strike(stroke);
            wrote = true;
        }
        wrote
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Placed {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) scale: f64,
}

impl Placed {
    fn of(region: &reis::event::Region) -> Self {
        Self {
            x: f64::from(region.x),
            y: f64::from(region.y),
            width: f64::from(region.width),
            height: f64::from(region.height),
            scale: f64::from(region.scale),
        }
    }
}

fn holds(region: &reis::event::Region, x: f64, y: f64) -> bool {
    let (left, top) = (f64::from(region.x), f64::from(region.y));
    (left..left + f64::from(region.width)).contains(&x)
        && (top..top + f64::from(region.height)).contains(&y)
}

fn text_parts(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let (part, rest) = text.split_at(text.floor_char_boundary(TEXT_BYTES));
        text = rest;
        Some(part)
    })
}

fn now() -> u64 {
    let time = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    u64::try_from(time.tv_sec).unwrap_or_default() * 1_000_000
        + u64::try_from(time.tv_nsec).unwrap_or_default() / 1_000
}
