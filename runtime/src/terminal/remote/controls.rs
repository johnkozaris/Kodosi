//! What this device asks of a session on another computer, one control after the other.

use std::collections::{HashSet, VecDeque};

use futures_util::{FutureExt as _, future::BoxFuture};
use serde_json::Value;
use tokio::{
    sync::{OwnedSemaphorePermit, oneshot},
    time::Instant,
};
use uuid::Uuid;

use super::{reconnecting, screen::Screen};
use crate::{
    Error, Result,
    network::{
        CONTROL_TIMEOUT, Moment, RemoteControl, TerminalControl, TypingLine, Words, unconfirmed,
    },
    terminal::{TYPING, input_lost, mailbox::Reply, someone_typing, views::Views},
    text::Text,
};

const MOST_QUEUED: usize = 64;

/// A control that waits for its turn.
pub(super) struct Queued {
    pub(super) view: Option<Uuid>,
    pub(super) control: TerminalControl,
    pub(super) reply: Option<Reply<Value>>,
    /// The room that its input takes until it goes.
    pub(super) budget: Option<OwnedSemaphorePermit>,
    /// The view was focused all the time, only its app was away.
    pub(super) returning: bool,
    /// Its answer comes when the input arrived, not when it went out.
    pub(super) confirm: bool,
    /// Its input, which waits on the line of typing.
    pub(super) words: Option<Words>,
}

impl Queued {
    pub(super) const fn new(view: Option<Uuid>, control: TerminalControl) -> Self {
        Self {
            view,
            control,
            reply: None,
            budget: None,
            returning: false,
            confirm: false,
            words: None,
        }
    }

    fn answer(self, result: Result<Value>) {
        if let Some(reply) = self.reply {
            drop(reply.send(result));
        }
    }

    /// Says that it was not sent.
    pub(super) fn refuse(self, error: Error) {
        let input = matches!(
            self.control,
            TerminalControl::Paste { .. } | TerminalControl::Input { .. }
        );
        self.answer(Err(if input { error.before_send() } else { error }));
    }

    /// Says that it was not sent. What the person types on after it does not go in either.
    pub(super) fn lose(self, typing: &TypingLine, error: Error) {
        if let (Some(_), TerminalControl::Input { bytes }) = (self.view, &self.control) {
            typing.lose(bytes);
        }
        self.refuse(error);
    }

    /// Its input goes now, unless the line let go of it.
    fn release(self, words: Words, typing: &TypingLine) {
        if !typing.release(words) {
            return self.refuse(Error::Text(input_lost()));
        }
        drop(self.budget);
        let Some(reply) = self.reply else {
            return;
        };
        if !self.confirm {
            drop(reply.send(Ok(Value::Null)));
            return;
        }
        let delivered = tokio::time::timeout(CONTROL_TIMEOUT, typing.delivered());
        tokio::spawn(async move {
            drop(reply.send(match delivered.await {
                Ok(Ok(true)) => Ok(Value::Null),
                Ok(Ok(false)) => Err(Error::Text(input_lost()).before_send()),
                _ => Err(Error::from(unconfirmed())),
            }));
        });
    }

    pub(super) const fn is_input(&self) -> bool {
        matches!(self.control, TerminalControl::Input { .. })
    }

    fn awaits_answer(&self) -> bool {
        self.reply.as_ref().is_some_and(|reply| !reply.is_closed())
    }

    fn is_abandoned(&self) -> bool {
        self.reply.as_ref().is_some_and(oneshot::Sender::is_closed)
    }
}

/// What follows once the other computer did it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    Focused(bool),
    Sized(Uuid),
}

struct Sent {
    answer: BoxFuture<'static, crate::network::Result<Value>>,
    after: After,
    reply: Option<Reply<Value>>,
}

#[derive(Default)]
pub(super) struct Controls {
    queue: VecDeque<Queued>,
    sent: Option<Sent>,
    views: Views<Uuid>,
    /// Whether the other computer knows that a view here has the focus.
    focused: bool,
    /// A focused view that gets the size as soon as it says which one it wants.
    claiming: Option<Uuid>,
    /// Views that lost the focus with the connection and take no size when they get it back.
    returning: HashSet<Uuid>,
    typed: Option<Instant>,
}

impl Controls {
    pub(super) fn is_idle(&self) -> bool {
        self.queue.is_empty() && self.sent.is_none()
    }

    pub(super) fn has_waiting(&self) -> bool {
        !self.queue.is_empty()
    }

    /// Since when the first words wait that did not go yet.
    pub(super) fn words_since(&self) -> Option<Moment> {
        self.queue
            .iter()
            .find_map(|queued| Some(queued.words?.since))
    }

    pub(super) fn queue(
        &mut self,
        mut queued: Queued,
        screen: &Screen,
        typing: &TypingLine,
        lost: bool,
    ) {
        if self.queue.len() >= MOST_QUEUED {
            return queued.lose(typing, Error::Busy);
        }
        match (queued.view, &queued.control) {
            (Some(view), TerminalControl::Input { bytes }) => {
                if let Err(error) = screen.views().authorization(view) {
                    return queued.answer(Err(error));
                }
                self.typed = Some(Instant::now());
                if typing.lost_the_start_of(bytes) {
                    return queued.lose(typing, Error::Text(input_lost()));
                }
                if !self.has_size_of(view, screen) && !self.claims(view) {
                    self.queue.extend(self.claim(view));
                }
            }
            (Some(view), &TerminalControl::Focus { focused }) => {
                let returning = queued.returning;
                self.queue.push_back(queued);
                return self.focus(view, focused, returning, lost);
            }
            (_, TerminalControl::Paste { .. }) if lost => {
                return queued.refuse(Error::Text(reconnecting()));
            }
            (None, TerminalControl::Input { .. } | TerminalControl::Paste { .. })
                if self.typed.is_some_and(|at| at.elapsed() < TYPING) =>
            {
                return queued.refuse(Error::Text(someone_typing()));
            }
            _ => {}
        }
        if let TerminalControl::Input { bytes } = &mut queued.control {
            queued.words = Some(typing.write(std::mem::take(bytes)));
            if queued.view.is_some() && typing.waits_for_little() {
                return self.type_on(queued);
            }
        }
        self.queue.push_back(queued);
    }

    /// All words that wait go in or none of them, so it is enough that the first ones of a view wait
    /// for their answer. A person can type more than may wait for one.
    fn type_on(&mut self, mut queued: Queued) {
        let its = |before: &&Queued| before.view == queued.view && before.is_input();
        if self.queue.iter().filter(its).any(Queued::awaits_answer)
            && let Some(reply) = queued.reply.take()
        {
            drop(reply.send(Ok(Value::Null)));
        }
        if queued.reply.is_none()
            && let Some(last) = self.queue.back_mut()
            && last.view == queued.view
            && let (Some(words), Some(more)) = (&mut last.words, queued.words)
            && words.join(more)
        {
            if let (Some(room), Some(more)) = (&mut last.budget, queued.budget.take()) {
                room.merge(more);
            }
            return;
        }
        self.queue.push_back(queued);
    }

    fn focus(&mut self, view: Uuid, focused: bool, returning: bool, lost: bool) {
        if !focused {
            if lost {
                self.returning.insert(view);
            }
            self.claiming.take_if(|claiming| *claiming == view);
        } else if !self.returning.remove(&view) && !returning {
            match self.claim(view) {
                Some(claim) => self.queue.push_back(claim),
                None => self.claiming = Some(view),
            }
        }
    }

    fn claim(&self, view: Uuid) -> Option<Queued> {
        let size = self.views.wanted(view)?;
        let control = TerminalControl::Resize { size, claim: true };
        Some(Queued::new(Some(view), control))
    }

    fn has_size_of(&self, view: Uuid, screen: &Screen) -> bool {
        self.views.wanted(view).map(|wanted| wanted.grid) == screen.size()
    }

    fn claims(&self, view: Uuid) -> bool {
        self.queue.iter().any(|queued| {
            queued.view == Some(view)
                && matches!(queued.control, TerminalControl::Resize { claim: true, .. })
        }) || self
            .sent
            .as_ref()
            .is_some_and(|sent| sent.after == After::Sized(view))
    }

    /// Whether input waits until the other computer has more of what was typed before.
    pub(super) fn waits_for_room(&self, typing: &TypingLine) -> bool {
        self.sent.is_none()
            && self.queue.front().is_some_and(Queued::is_input)
            && !typing.has_room()
    }

    /// Sends the next control when the one before it has its answer. What is typed goes without
    /// one.
    pub(super) fn send_next(&mut self, screen: &Screen, host: &RemoteControl, typing: &TypingLine) {
        if self.sent.is_some() || !screen.is_there() {
            return;
        }
        self.forget_gone(screen);
        let focused = self.views.focused();
        if focused != self.focused {
            let control = Queued::new(None, TerminalControl::Focus { focused });
            return self.send(control, After::Focused(focused), host);
        }
        while !self.waits_for_room(typing)
            && let Some(mut queued) = self.queue.pop_front()
        {
            if let Some(words) = queued.words {
                queued.release(words, typing);
                continue;
            }
            if queued.is_abandoned() {
                continue;
            }
            match self.prepare(&mut queued, screen) {
                Ok(Some(after)) => return self.send(queued, after, host),
                Ok(None) => queued.answer(Ok(Value::Null)),
                Err(error) => queued.answer(Err(error)),
            }
        }
    }

    fn forget_gone(&mut self, screen: &Screen) {
        for view in self.views.gone() {
            if self.views.size_holder() == Some(view) {
                self.give_size_back(view, screen);
            }
            self.views.remove(view);
        }
        let there = |view: &Uuid| screen.views().contains(*view);
        self.returning.retain(there);
        self.claiming.take_if(|view| !there(view));
    }

    fn give_size_back(&mut self, owner: Uuid, screen: &Screen) {
        if screen.size().is_none() || !self.has_size_of(owner, screen) {
            return;
        }
        let next = self.views.next_holder();
        let Some((view, size)) = next.and_then(|(id, view)| Some((id, view.wanted?))) else {
            return;
        };
        let resizes = |queued: &Queued| {
            queued.view == Some(view) && matches!(queued.control, TerminalControl::Resize { .. })
        };
        if !self.queue.iter().any(resizes) {
            let control = TerminalControl::Resize { size, claim: false };
            self.queue.push_back(Queued::new(Some(view), control));
        }
    }

    /// What will follow from a control, or nothing when the other computer need not hear it.
    fn prepare(&mut self, queued: &mut Queued, screen: &Screen) -> Result<Option<After>> {
        let lifetime = match queued.view {
            Some(view) => Some((view, screen.views().authorization(view)?)),
            None => None,
        };
        Ok(Some(match &mut queued.control {
            TerminalControl::Focus { focused } => {
                let (view, lifetime) = lifetime.ok_or(Error::Stale)?;
                self.views.entry(view, &lifetime).focused = *focused;
                *focused = self.views.focused();
                if *focused == self.focused {
                    return Ok(None);
                }
                After::Focused(*focused)
            }
            TerminalControl::Resize { size, claim } => {
                let (view, lifetime) = lifetime.ok_or(Error::Stale)?;
                self.views.entry(view, &lifetime).wanted = Some(*size);
                *claim = *claim || self.claiming == Some(view);
                self.views.may_resize(view, *claim)?;
                self.claiming.take_if(|claiming| *claiming == view);
                After::Sized(view)
            }
            _ => After::Nothing,
        }))
    }

    fn send(&mut self, queued: Queued, after: After, host: &RemoteControl) {
        let host = host.clone();
        let Queued { control, reply, .. } = queued;
        self.sent = Some(Sent {
            answer: Box::pin(async move { host.send_control(control).await }),
            after,
            reply,
        });
    }

    pub(super) async fn answer(&mut self) -> crate::network::Result<Value> {
        match &mut self.sent {
            Some(sent) => sent.answer.as_mut().await,
            None => std::future::pending().await,
        }
    }

    /// The answer that is already here, when the connection ends.
    pub(super) fn last_answer(&mut self) -> Option<crate::network::Result<Value>> {
        self.sent.as_mut()?.answer.as_mut().now_or_never()
    }

    /// After an error nobody knows what the other computer has, so the connection must start over.
    pub(super) fn answered(&mut self, answer: crate::network::Result<Value>) -> Result<()> {
        let sent = self.sent.take().ok_or(Error::Stopped)?;
        let error = match answer {
            Ok(answer) => {
                match sent.after {
                    After::Focused(focused) => self.focused = focused,
                    After::Sized(view) => self.views.take_size(view),
                    After::Nothing => {}
                }
                if let Some(reply) = sent.reply {
                    drop(reply.send(Ok(answer)));
                }
                return Ok(());
            }
            Err(error) => error,
        };
        let unsure = matches!(sent.after, After::Focused(_))
            || matches!(
                error,
                crate::network::Error::Closed | crate::network::Error::Stale
            );
        let words = error.text();
        if let Some(reply) = sent.reply {
            drop(reply.send(Err(error.into())));
        }
        if unsure {
            return Err(Error::Text(text!(
                "The session's computer did not confirm the control ({error}), and Kodosi did not send it again.",
                error = words
            )));
        }
        Ok(())
    }

    /// The connection is gone. What was sent has no answer, and a paste must not wait.
    pub(super) fn interrupted(&mut self, reason: &Text) {
        self.refuse_sent(reason);
        for queued in std::mem::take(&mut self.queue) {
            if matches!(queued.control, TerminalControl::Paste { .. }) {
                queued.refuse(Error::Text(reconnecting()));
            } else {
                self.queue.push_back(queued);
            }
        }
    }

    pub(super) const fn disconnected(&mut self) {
        self.focused = false;
        self.views.free_size();
    }

    fn refuse_sent(&mut self, reason: &Text) {
        if let Some(reply) = self.sent.take().and_then(|sent| sent.reply) {
            drop(reply.send(Err(Error::Text(reason.clone()))));
        }
    }

    /// The words that wait do not go in any more.
    pub(super) fn refuse_words(&mut self, typing: &TypingLine, reason: &Text) {
        let waiting = std::mem::take(&mut self.queue).into_iter();
        let (words, others) = waiting.partition(Queued::is_input);
        self.queue = others;
        for queued in words {
            queued.refuse(Error::Text(reason.clone()));
        }
        typing.give_up();
    }

    pub(super) fn refuse_waiting(&mut self, reason: &Text) {
        for queued in self.queue.drain(..) {
            queued.refuse(Error::Text(reason.clone()));
        }
    }

    pub(super) fn close(&mut self, typing: &TypingLine, reason: &Text) {
        self.refuse_words(typing, reason);
        self.refuse_waiting(reason);
        self.refuse_sent(reason);
    }
}
