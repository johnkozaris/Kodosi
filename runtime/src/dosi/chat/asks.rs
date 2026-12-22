//! What this device asked a computer, and what became of it.

use super::*;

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
                if let Some(ask) = self
                    .asks
                    .iter_mut()
                    .find(|ask| ask.turn == failed.item.turn)
                {
                    ask.state = Asked::Failed;
                }
                current.show_failure(failed.item.clone(), failed.notice.clone());
            }
        }
        let requests = shared.outbox.requests().cloned().collect::<Vec<_>>();
        for record in requests {
            let (conversation, computer, context, voice, item) = match record {
                DosiRecord::Ask {
                    conversation,
                    computer,
                    context,
                    voice,
                    item,
                } => (conversation, computer, context, voice, item),
                DosiRecord::Item { conversation, item } => {
                    self.confirm_answer(&conversation, &item);
                    continue;
                }
                _ => continue,
            };
            let current = self
                .conversation
                .as_ref()
                .map(|current| current.id.as_str());
            if self.marks.below(&conversation)
                || self.marks.settled(&item.turn)
                || self.marks.withdrawn(&item.turn)
                || current.is_some_and(|current| current > conversation.as_str())
            {
                self.retract(&item.turn);
                continue;
            }
            if current != Some(conversation.as_str()) {
                self.leave();
                self.conversation = Some(Conversation::new(conversation, item.at));
            }
            let from = self.device.clone();
            self.record_ask((computer, from), (context, voice), item, None);
        }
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
                && !self.asks.iter().any(|ask| ask.turn == item.turn)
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
                    at: conversation::now(),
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

    pub(super) fn waiting(&self) -> impl Iterator<Item = &Ask> {
        self.asks
            .iter()
            .filter(|ask| matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn asked_here(&self) -> Option<&Ask> {
        self.asks.iter().find(|ask| {
            ask.state == Asked::Waiting
                && ask.computer.device == self.device
                && self.current_device(&ask.from)
        })
    }

    pub(in crate::dosi) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        self.marks.settle(turn);
        if let Some(conversation) = &mut self.conversation {
            conversation.opened(turn, sequence);
        }
        let Some(ask) = self.asks.iter_mut().find(|ask| ask.turn == turn) else {
            return;
        };
        if ask.state == Asked::Withdrawn
            && let Some(conversation) = self.conversation.as_mut()
        {
            conversation.reveal(turn);
        }
        ask.state = Asked::Taken;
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
            at: conversation::now(),
            body: DosiBody::Person {
                text: text.trim().to_owned(),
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
        let from = self.device.clone();
        self.record_ask((computer, from), (context, voice), item, None);
        Ok(turn)
    }

    pub(crate) fn unqueue(&mut self, item: &str) -> Result<()> {
        let turn = self
            .asks
            .iter()
            .find(|ask| ask.item == item)
            .map(|ask| ask.turn.clone());
        turn.map_or(Ok(()), |turn| self.take_back(&turn).map(drop))
    }

    /// Takes a request back that no computer took yet, and returns its words.
    pub(crate) fn take_back(&mut self, turn: &str) -> Result<Option<String>> {
        let waits = |ask: &&mut Ask| ask.turn == turn && ask.state == Asked::Waiting;
        let Some(ask) = self.asks.iter_mut().find(waits) else {
            return Ok(None);
        };
        let text = ask.text.clone();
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
                at: conversation::now(),
                body: DosiBody::Person {
                    text: choices.join("\n"),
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

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn close_own_questions(&mut self) {
        if !self.ready() {
            return;
        }
        let Some(conversation) = self.conversation.as_mut() else {
            return;
        };
        for item in conversation.close_questions(true) {
            self.out.item(&item);
            self.write(item);
        }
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

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn fail_queued(
        &mut self,
        queued: impl Iterator<Item = crate::dosi::DosiQueued>,
        reason: &crate::text::Text,
    ) {
        let mut failures = Vec::new();
        for message in queued {
            let item = DosiItem {
                at: conversation::time_of(&message.id).unwrap_or_else(conversation::now),
                id: message.id.clone(),
                turn: message.id,
                body: DosiBody::Person {
                    text: message.text,
                    attachments: message.attachments,
                },
                computer: None,
            };
            let notice = DosiItem::failure(&item.turn, reason);
            self.current();
            let Some(current) = &mut self.conversation else {
                continue;
            };
            let failed = self.out.give_back(current, item, notice);
            failures.extend(message.voice.is_none().then_some(failed));
        }
        if let Some(shared) = &mut self.shared {
            shared.outbox.fail(&[], failures);
        }
    }

    pub(super) fn fail_requests(&mut self, turns: &[String], reason: &crate::text::Text) {
        let mut failures = Vec::new();
        for turn in turns {
            let Some(ask) = self
                .asks
                .iter_mut()
                .find(|ask| ask.turn == *turn && ask.state == Asked::Waiting)
            else {
                continue;
            };
            ask.state = Asked::Failed;
            let Some(conversation) = self.conversation.as_mut() else {
                continue;
            };
            let notice = DosiItem::failure(turn, reason);
            if let Some(item) = conversation.item(&ask.item).cloned() {
                let failed = self.out.give_back(conversation, item, notice);
                failures.extend(ask.voice.is_none().then_some(failed));
            } else {
                self.out.item(&notice);
                self.out.snapshot = true;
                conversation.place(notice);
            }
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
            self.asks
                .iter()
                .filter(|ask| ask.state == Asked::Waiting && stranger(ask))
                .map(|ask| ask.turn.clone())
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
    fn give_back(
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
