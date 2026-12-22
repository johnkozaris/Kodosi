use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use stream::viewer::{Input, MouseAction};
use tokio::{io::AsyncWriteExt as _, sync::mpsc};

use super::{Live, capture::reshaped, tokio_now};
use crate::{
    host::Writing,
    link::{self, FromHelper, MOST_CLIPBOARD, Message, ToHelper},
};

pub(super) const HELPER_MESSAGES: usize = 256;
pub(super) const QUIT_LIMIT: Duration = Duration::from_secs(2);

pub(super) async fn write_commands(
    mut writer: Writing,
    mut commands: mpsc::Receiver<ToHelper>,
    authorized: Arc<AtomicU64>,
) {
    let hovering = |command: &ToHelper| matches!(command, ToHelper::Input { input } | ToHelper::WindowInput { input, .. } if input.hover());
    let retired = |command: &ToHelper| matches!(command, ToHelper::WindowInput { serial, .. } if *serial != authorized.load(Ordering::Acquire));
    let mut pressed = false;
    while let Some(mut command) = commands.recv().await {
        while !pressed && hovering(&command) {
            let Ok(next) = commands.try_recv() else { break };
            if !hovering(&next)
                && !retired(&command)
                && writer.write_all(&link::json(&command)).await.is_err()
            {
                return;
            }
            command = next;
        }
        if retired(&command) {
            continue;
        }
        match &command {
            ToHelper::Input {
                input: Input::Mouse { action, .. },
            }
            | ToHelper::WindowInput {
                input: Input::Mouse { action, .. },
                ..
            } => match action {
                MouseAction::Press => pressed = true,
                MouseAction::Release => pressed = false,
                MouseAction::Move | MouseAction::Wheel => {}
            },
            ToHelper::Fence { .. } | ToHelper::Stop => pressed = false,
            _ => {}
        }
        if writer.write_all(&link::json(&command)).await.is_err() {
            return;
        }
    }
}

impl Live {
    pub(super) fn hear(&mut self, message: Message<FromHelper>) -> bool {
        match message {
            Message::Frame {
                generation,
                picture,
            } => {
                if self.capture.is_some() && generation == self.generation {
                    self.frame(picture);
                }
            }
            Message::Said(said) => match said {
                FromHelper::Hello { .. } => {}
                FromHelper::Sources { sources } => {
                    let before = self.capture;
                    self.sources = sources;
                    self.catalog.send_modify(|catalog| {
                        catalog.windows.clone_from(&self.sources.windows);
                        catalog.listed = catalog.listed.wrapping_add(1);
                    });
                    if let Some((_, target)) = self.pinned
                        && !self.sources.windows.iter().any(|w| w.identity() == target)
                    {
                        return false;
                    }
                    for seat in self.seats.values_mut() {
                        seat.has_sources = false;
                    }
                    self.show(self.next_source());
                    if self.resizing.is_none() && reshaped(before, self.capture) {
                        self.resizing = before.map(|capture| capture.size);
                    }
                }
                FromHelper::Access { access } => {
                    self.catalog.send_modify(|catalog| catalog.access = access);
                    if self.pinned.is_some() && (!access.screen || !access.input) {
                        return false;
                    }
                    let changed = access != self.access;
                    if self.access.input && !access.input {
                        self.release_inputs();
                    }
                    self.access = access;
                    for reply in self.access_waiters.drain(..) {
                        let _ = reply.send(access);
                    }
                    if changed {
                        self.capture_failed_at = None;
                        self.update_capture();
                        self.dirty = true;
                    }
                }
                FromHelper::Away { away } => {
                    self.catalog.send_modify(|catalog| catalog.away = away);
                    if self.pinned.is_some() && away.is_some() {
                        return false;
                    }
                    self.away = away;
                    self.capture_failed_at = None;
                    self.update_capture();
                    self.dirty = true;
                }
                FromHelper::Pointer { generation, .. } | FromHelper::Copied { generation, .. }
                    if self.capture.is_none() || generation != self.generation => {}
                FromHelper::Pointer { pointer, .. } => {
                    if self.dirty
                        || pointer.is_some_and(|next| {
                            self.pointer.is_none_or(|at| at.shape != next.shape)
                        })
                    {
                        self.pointer = pointer;
                        self.publish();
                    } else if self.pointer != pointer {
                        self.pointer = pointer;
                        for seat in self.seats.values().filter(|seat| seat.watching) {
                            seat.mailbox.motion(pointer);
                        }
                    }
                }
                FromHelper::Shape { shape } => {
                    self.shapes.remember(shape.id, shape);
                }
                FromHelper::Copied { text, .. } => {
                    if self.pinned.is_none() && text.len() <= MOST_CLIPBOARD {
                        self.copied = Some(text);
                        self.publish();
                    }
                }
                FromHelper::Interrupted | FromHelper::Obstructed => {
                    if self.pinned.is_some() {
                        let obstructed = matches!(said, FromHelper::Obstructed);
                        self.interrupted(!obstructed, obstructed);
                    }
                }
                FromHelper::Fenced { serial, accepted } => {
                    if serial != self.serial {
                        return false;
                    }
                    let Some(fence) = self.fence.take() else {
                        return false;
                    };
                    if !accepted {
                        let _ = fence.reply.send(false);
                        return false;
                    }
                    if fence.ending {
                        self.pinned = None;
                        self.chosen = false;
                        self.capture_failed_at = None;
                        self.show(self.pick());
                        let _ = fence.reply.send(true);
                        return true;
                    }
                    if let Some((ref name, number, _)) = fence.writer {
                        let Some(seat) = self
                            .seats
                            .get_mut(name)
                            .filter(|seat| seat.number == number && seat.watching)
                        else {
                            let _ = fence.reply.send(false);
                            return false;
                        };
                        seat.fresh_after = self.flow.latest();
                        seat.fresh = false;
                        self.take_control(name);
                        self.update_capture();
                    }
                    self.writer = fence.writer;
                    self.publish();
                    if self.writer.is_some() {
                        self.authorized.store(serial, Ordering::Release);
                        self.flow.refresh();
                    }
                    let _ = fence.reply.send(true);
                }
                FromHelper::Stopped => {
                    if self.pinned.is_some() {
                        self.catalog.send_modify(|catalog| catalog.stopped = true);
                    } else {
                        (self.calls.stopped)();
                    }
                    return false;
                }
                FromHelper::Failed {
                    generation,
                    problem,
                } => {
                    if generation.is_some_and(|id| id != self.generation || self.capture.is_none())
                    {
                        return true;
                    }
                    if self.failure.as_ref() != Some(&problem) {
                        (self.calls.problem)(&format!("the screen's capture failed: {problem}"));
                        self.failure = Some(problem);
                    }
                    self.stop_video();
                    self.capture = None;
                    self.capture_failed_at = Some(tokio_now());
                }
                FromHelper::Unnoticed => (self.calls.problem)(
                    "nothing on the computer says who watches its screen: its desktop shows no tray and no notifications",
                ),
            },
        }
        true
    }

    pub(super) fn say(&mut self, message: ToHelper) {
        self.pending.push(message);
    }

    pub(super) async fn flush(&mut self) -> bool {
        let control = self.control.as_deref();
        for command in self.flow.commands(control, tokio_now()) {
            self.pending.push(ToHelper::Encoder { command });
        }
        for message in self.pending.drain(..) {
            match self.helper.try_send(message) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => return false,
                Err(mpsc::error::TrySendError::Full(message)) => {
                    if !matches!(
                        tokio::time::timeout(QUIT_LIMIT, self.helper.send(message)).await,
                        Ok(Ok(()))
                    ) {
                        return false;
                    }
                }
            }
        }
        true
    }
}
