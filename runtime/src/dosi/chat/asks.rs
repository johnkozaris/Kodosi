//! What this device asked a computer, and what became of it.

use tokio::time::Instant;
use uuid::Uuid;

use super::{Chat, MAX_WAITING, Output};
use crate::{
    Error, Result,
    dosi::{
        DosiBody, DosiComputer, DosiItem, DosiRecord, DosiVoice,
        conversation::{Ask, Asked, Conversation},
        outbox::Failed,
    },
};

impl Chat {
    /// Shows again what an earlier run queued and what came back to the person.
    pub(super) fn restore_requests(&mut self) {
        let Some(shared) = &self.shared else {
            return;
        };
        for failed in shared.outbox.failures() {
            if self.marks.below(&failed.conversation) {
                continue;
            }
            let current = self.conversation.get_or_insert_with(|| {
                Conversation::new(failed.conversation.clone(), failed.item.at)
            });
            if current.id == failed.conversation && current.item(&failed.notice.id).is_none() {
                current.show_failure(failed.item.clone(), failed.notice.clone());
            }
        }
        let requests = shared.outbox.requests().cloned().collect::<Vec<_>>();
        for record in requests {
            match record {
                DosiRecord::Ask {
                    conversation,
                    computer,
                    context,
                    voice,
                    item,
                } => {
                    let ask = Ask {
                        computer,
                        from: self.device.clone(),
                        context,
                        voice,
                        state: Asked::Waiting,
                    };
                    self.restore_ask(conversation, item, ask);
                }
                DosiRecord::Item { conversation, item } => {
                    self.confirm_answer(&conversation, &item);
                }
                _ => {}
            }
        }
    }

    fn restore_ask(&mut self, conversation: String, item: DosiItem, ask: Ask) {
        let current = self.conversation_id();
        if self.marks.below(&conversation)
            || self.marks.settled(&item.turn)
            || self.marks.withdrawn(&item.turn)
            || current.is_some_and(|current| current > conversation.as_str())
        {
            return self.retract(&item.turn);
        }
        if current != Some(conversation.as_str()) {
            self.leave();
            self.conversation = Some(Conversation::new(conversation, item.at));
        }
        self.record_ask(item, ask, None);
    }

    pub(super) fn retract(&mut self, turn: &str) {
        if let Some(shared) = &mut self.shared {
            shared.outbox.retract(turn);
        }
    }

    /// `current` is the chat from now on, and nothing goes to an earlier one. What nobody took there comes back to
    /// the person, who decides what to send again. A new chat that they start here clears what came back before.
    pub(super) fn arrive(&mut self, current: &mut Conversation, cleared: bool) {
        let mut unread = std::mem::take(&mut self.unread);
        unread.retain(|item| {
            !self.marks.settled(&item.turn)
                && !self.marks.withdrawn(&item.turn)
                && current.item(&item.id).is_none()
        });
        let raised = self.marks.raise(&current.id);
        let mut failures = Vec::new();
        let mut attempted = None;
        if raised && let Some(shared) = &mut self.shared {
            let retired = shared.outbox.retire(&current.id);
            let earlier = retired.earlier.into_iter().filter(|_| !cleared);
            for failed in earlier.chain(retired.answers) {
                let notice = DosiItem {
                    id: Uuid::now_v7().to_string(),
                    at: crate::clock::now_signed_ms(),
                    ..failed.notice
                };
                failures.push(self.out.give_back(current, failed.item, notice));
            }
            for (item, sent) in retired.typed {
                if sent {
                    attempted = Some(item.turn.clone());
                }
                if !unread.iter().any(|known| known.turn == item.turn) {
                    unread.push(item);
                }
            }
        }
        for item in unread {
            // The same chat can also come back without a message, after the server lost its records.
            let reason = if !raised || attempted.as_ref() == Some(&item.turn) {
                text!("Dosi could not confirm delivery. Check before sending again.")
            } else {
                text!("This message was not sent to the new conversation.")
            };
            let notice = DosiItem::failure(&item.turn, &reason);
            failures.push(self.out.give_back(current, item, notice));
        }
        if let Some(shared) = &mut self.shared {
            shared.outbox.fail(&[], failures);
        }
    }

    pub(in crate::dosi) fn waiting(&self) -> impl Iterator<Item = (&DosiItem, &Ask)> {
        self.asks().filter(|(_, ask)| ask.waits())
    }

    pub(in crate::dosi) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        self.marks.settle(turn);
        if let Some(conversation) = &mut self.conversation {
            conversation.opened(turn, sequence);
        }
    }

    /// Asks another computer of the person. Returns the turn that answers.
    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<crate::dosi::DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        voice: Option<DosiVoice>,
    ) -> Result<String> {
        if self.shared.is_none() {
            return Err(Error::Refused(text!(
                "Sign in on this device to talk with Dosi on your computers."
            )));
        }
        let computer = computer
            .filter(|computer| !computer.device.is_empty() && computer.device != self.device)
            .ok_or_else(|| Error::Refused(text!("Choose one of your computers for Dosi.")))?;
        if !self.ready() || self.waiting().count() >= MAX_WAITING {
            return Err(Error::Busy);
        }
        let id = self
            .conversation
            .as_ref()
            .map_or_else(|| self.fresh_id(), |current| current.id.clone());
        let turn = Uuid::now_v7().to_string();
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: turn.clone(),
            at: crate::clock::now_signed_ms(),
            body: DosiBody::Person {
                text: text.trim().to_owned(),
                from_note: None,
                attachments,
            },
            computer: None,
        };
        let request = DosiRecord::Ask {
            conversation: id.clone(),
            computer: computer.clone(),
            context: context.clone(),
            voice,
            item: item.clone(),
        };
        self.retry_now();
        let shared = self.shared.as_mut().ok_or(Error::Stale)?;
        if self.conversation.is_none() {
            shared.begin_with(id.clone(), request)?;
            let mut current = Conversation::begun(id);
            self.arrive(&mut current, false);
            self.conversation = Some(current);
        } else {
            shared.push(request)?;
        }
        let ask = Ask {
            computer,
            from: self.device.clone(),
            context,
            voice,
            state: Asked::Waiting,
        };
        self.record_ask(item, ask, None);
        self.person_spoke(true);
        Ok(turn)
    }

    pub(crate) fn unqueue(&mut self, item: &str) -> Result<()> {
        let asked = self.waiting().find(|(asked, _)| asked.id == item);
        let turn = asked.map(|(asked, _)| asked.turn.clone());
        turn.map_or(Ok(()), |turn| self.take_back(&turn).map(drop))
    }

    /// Nobody waits for the answer in this turn any more. It stops, or it goes to no computer and gives its words back.
    pub(crate) fn let_go(&mut self, turn: &str) -> Result<Option<String>> {
        if self.works_on(turn) {
            self.stop();
            return Ok(None);
        }
        self.take_back(turn)
    }

    /// Takes a request back that no computer took yet, and returns its words.
    fn take_back(&mut self, turn: &str) -> Result<Option<String>> {
        let asked = self.conversation.as_mut();
        let asked = asked.and_then(|conversation| conversation.ask_mut(turn));
        let Some((item, ask)) = asked.filter(|(_, ask)| ask.state == Asked::Waiting) else {
            return Ok(None);
        };
        let DosiBody::Person { text, .. } = &item.body else {
            return Ok(None);
        };
        let text = text.clone();
        if let Some(shared) = &mut self.shared
            && shared.outbox.cancel(turn)?
        {
            shared.resume();
            ask.state = Asked::Withdrawing;
            self.out.snapshot = true;
        } else {
            self.withdrawn(turn);
            self.marks.settle(turn);
        }
        Ok(Some(text))
    }

    /// Answers a question of Dosi. Returns it answered if this computer asked it.
    pub(crate) fn answer(&mut self, item: &str, choices: Vec<String>) -> Result<Option<DosiItem>> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        self.retry_now();
        self.person_spoke(true);
        let conversation = self
            .conversation
            .as_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        let answer = DosiItem {
            computer: None,
            ..conversation
                .propose(item, choices.clone())
                .map_err(Error::Text)?
        };
        if conversation.mine(item) {
            let conversation = conversation.id.clone();
            self.try_append(DosiRecord::Item {
                conversation,
                item: answer,
            })?;
            let conversation = self.conversation.as_mut().ok_or(Error::Stale)?;
            let answered = conversation.answer(item, choices).map_err(Error::Text)?;
            self.out.item(&answered);
            return Ok(Some(answered));
        }
        let review = Failed {
            conversation: conversation.id.clone(),
            item: DosiItem {
                id: Uuid::now_v7().to_string(),
                turn: item.to_owned(),
                at: crate::clock::now_signed_ms(),
                body: DosiBody::Person {
                    text: choices.join("\n"),
                    from_note: None,
                    attachments: Vec::new(),
                },
                computer: None,
            },
            notice: DosiItem::failure(
                item,
                &text!("Dosi could not confirm delivery. Check before sending again."),
            ),
        };
        let shared = self.shared.as_mut().ok_or(Error::Stale)?;
        shared.outbox.answer(answer, review)?;
        conversation.clear_failure(item);
        self.out.snapshot = true;
        Ok(None)
    }

    /// Stops a turn that runs on another computer.
    pub(crate) fn stop(&mut self) {
        let running = self.remote().is_some_and(|remote| !remote.stopping());
        let Some(remote) = self.remote.as_mut().filter(|_| running) else {
            return;
        };
        remote.stopping = Some(Instant::now());
        let turn = remote.turn.clone();
        self.retry_now();
        self.append(DosiRecord::Stop { turn });
        self.out.snapshot = true;
    }

    /// Requests that nobody takes come back to the person.
    pub(super) fn fail_requests(&mut self, turns: &[String], reason: &crate::text::Text) {
        let mut failures = Vec::new();
        for turn in turns {
            let Some(conversation) = self.conversation.as_mut() else {
                break;
            };
            let asked = conversation.ask_mut(turn);
            let Some((item, ask)) = asked.filter(|(_, ask)| ask.state == Asked::Waiting) else {
                continue;
            };
            let (item, typed) = (item.clone(), ask.voice.is_none());
            let notice = DosiItem::failure(turn, reason);
            let failed = self.out.give_back(conversation, item, notice);
            failures.extend(typed.then_some(failed));
        }
        if let Some(shared) = &mut self.shared {
            shared.outbox.fail(turns, failures);
        }
    }

    /// Nothing goes to a computer that the person removed, and nothing of a removed device runs here.
    pub(super) fn drop_strangers(&mut self) {
        let Some(devices) = &self.devices else {
            return;
        };
        let turns_where = |stranger: &dyn Fn(&Ask) -> bool| {
            self.asks()
                .filter(|(_, ask)| ask.state == Asked::Waiting && stranger(ask))
                .map(|(item, _)| item.turn.clone())
                .collect::<Vec<_>>()
        };
        // A server receipt retires the outbox entry before the chosen
        // computer opens the turn. The ask still owns that waiting period.
        let removed = turns_where(&|ask| !devices.contains(&ask.computer.device));
        let strangers =
            turns_where(&|ask| ask.computer.device == self.device && !devices.contains(&ask.from));
        if !removed.is_empty() {
            self.fail_requests(&removed, &text!("Choose one of your computers for Dosi."));
        }
        for turn in strangers {
            self.withdrawn(&turn);
            self.marks.settle(&turn);
            self.append(DosiRecord::Stop { turn });
        }
    }
}

impl Output {
    pub(in crate::dosi) fn item(&mut self, item: &DosiItem) {
        self.items.push(item.clone());
    }

    /// Shows words that did not get where they should, and why.
    pub(super) fn give_back(
        &mut self,
        conversation: &mut Conversation,
        item: DosiItem,
        notice: DosiItem,
    ) -> Failed {
        conversation.show_failure(item.clone(), notice.clone());
        self.item(&notice);
        self.snapshot = true;
        Failed {
            conversation: conversation.id.clone(),
            item,
            notice,
        }
    }
}
