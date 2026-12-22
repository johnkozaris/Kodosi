//! What this device asked a computer, and what became of it.

use super::*;

impl Chat {
    pub(super) fn restore_requests(&mut self, out: &mut Output) {
        let Log::Shared(shared) = &self.log else {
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
                    self.confirm_answer(&conversation, &item, out);
                    continue;
                }
                _ => continue,
            };
            if self.marks.below(&conversation)
                || self.marks.settled(&item.turn)
                || self.marks.withdrawn(&item.turn)
                || self
                    .conversation
                    .as_ref()
                    .is_some_and(|current| current.id > conversation)
            {
                self.retract(&item.turn);
                continue;
            }
            if self
                .conversation
                .as_ref()
                .is_none_or(|current| current.id != conversation)
            {
                self.leave();
                self.conversation = Some(Conversation::new(conversation, item.at));
            }
            self.record_ask(
                (computer, self.device.clone()),
                (context, voice),
                item,
                None,
                out,
            );
        }
    }

    pub(super) fn retract(&mut self, turn: &str) {
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.retract(turn);
        }
    }

    /// `current` is the chat from now on, and nothing goes to an earlier one. What nobody took there comes back to
    /// the person, who decides what to send again. A new chat that they start here clears what came back before.
    pub(super) fn arrive(&mut self, current: &mut Conversation, cleared: bool, out: &mut Output) {
        let mut unread = std::mem::take(&mut self.unread);
        unread.retain(|item| {
            !self.marks.settled(&item.turn)
                && !self.marks.withdrawn(&item.turn)
                && !self.asks.iter().any(|ask| ask.turn == item.turn)
        });
        let raised = self.marks.raise(&current.id);
        let mut failures = Vec::new();
        let mut attempted = None;
        if raised && let Log::Shared(shared) = &mut self.log {
            let retired = shared.outbox.retire(&current.id);
            let earlier = retired.earlier.into_iter().filter(|_| !cleared);
            for failed in earlier.chain(retired.answers.into_values()) {
                let notice = DosiItem {
                    id: Uuid::now_v7().to_string(),
                    at: conversation::now(),
                    ..failed.notice
                };
                failures.push(Self::give_back(current, failed.item, notice, out));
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
            failures.push(Self::give_back(current, item, notice, out));
        }
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(&[], failures);
        }
        if raised {
            self.marked();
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
                && !self.device.is_empty()
                && ask.computer.device == self.device
                && self.current_device(&ask.from)
        })
    }

    pub(in crate::dosi) fn opened(&mut self, turn: &str, sequence: Option<u64>) {
        self.settle_turn(turn);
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

    pub(in crate::dosi) fn ask(
        &mut self,
        text: &str,
        attachments: Vec<crate::dosi::DosiAttachment>,
        context: Option<String>,
        computer: DosiComputer,
        voice: Option<DosiVoice>,
        out: &mut Output,
    ) -> Result<()> {
        if self.book_user().is_none() {
            return Err(Error::Refused(text!(
                "Sign in on this device to talk with Dosi on your computers."
            )));
        }
        if computer.device.is_empty() || computer.device == self.device {
            return Err(Error::Refused(text!(
                "Choose one of your computers for Dosi."
            )));
        }
        if !self.ready() || self.waiting().count() >= MAX_WAITING {
            return Err(Error::Busy);
        }
        let id = self
            .conversation
            .as_ref()
            .map_or_else(|| self.fresh_id(), |current| current.id.clone());
        let item = DosiItem {
            id: Uuid::now_v7().to_string(),
            turn: Uuid::now_v7().to_string(),
            at: conversation::now(),
            body: DosiBody::Person {
                text: text.to_owned(),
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
        let Log::Shared(shared) = &mut self.log else {
            return Err(Error::Stale);
        };
        let write = if self.conversation.is_none() {
            let write = shared.begin_with(id.clone(), request)?;
            let mut current = Conversation::begun(id);
            self.arrive(&mut current, false, out);
            self.conversation = Some(current);
            write
        } else {
            shared.push(request)?
        };
        if write.is_some() {
            out.write = write;
        }
        self.record_ask(
            (computer, self.device.clone()),
            (context, voice),
            item,
            None,
            out,
        );
        Ok(())
    }

    pub(in crate::dosi) fn take_back(&mut self, item: &str, out: &mut Output) -> Result<()> {
        let Some(turn) = self
            .asks
            .iter()
            .find(|ask| ask.item == item && ask.state == Asked::Waiting)
            .map(|ask| ask.turn.clone())
        else {
            return Ok(());
        };
        self.take_back_turn(&turn, out)?;
        Ok(())
    }

    pub(crate) fn take_back_turn(
        &mut self,
        turn: &str,
        out: &mut Output,
    ) -> Result<Option<String>> {
        let Some(ask) = self
            .asks
            .iter_mut()
            .find(|ask| ask.turn == turn && ask.state == Asked::Waiting)
        else {
            return Ok(None);
        };
        let text = ask.text.clone();
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.cancel(turn)?
        {
            ask.state = Asked::Withdrawing;
            out.snapshot = true;
            let write = shared.outbox.next();
            self.send_or_retry(write, out);
        } else {
            self.hold(|chat| {
                chat.withdrawn(turn, out);
                chat.settle_turn(turn);
            });
        }
        Ok(Some(text))
    }

    pub(in crate::dosi) fn submit_answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<Option<DosiItem>> {
        if !self.ready() {
            return Err(Error::Busy);
        }
        let conversation = self
            .conversation
            .as_mut()
            .ok_or_else(|| Error::Refused(text!("Dosi has no conversation.")))?;
        if conversation.mine(item) {
            let answer = conversation
                .propose(item, choices.clone())
                .map_err(Error::Text)?;
            let record = DosiRecord::Item {
                conversation: conversation.id.clone(),
                item: DosiItem {
                    computer: None,
                    ..answer
                },
            };
            self.try_append(record, out)?;
            let Some(conversation) = self.conversation.as_mut() else {
                return Err(Error::Stale);
            };
            let answered = conversation.answer(item, choices).map_err(Error::Text)?;
            out.item(&answered);
            return Ok(Some(answered));
        }
        let Log::Shared(shared) = &mut self.log else {
            return Err(Error::Stale);
        };
        let text = choices.join("\n");
        let mut answer = conversation.propose(item, choices).map_err(Error::Text)?;
        answer.computer = None;
        let review = Failed {
            conversation: conversation.id.clone(),
            item: DosiItem {
                id: Uuid::now_v7().to_string(),
                turn: item.to_owned(),
                at: conversation::now(),
                body: DosiBody::Person {
                    text,
                    attachments: Vec::new(),
                },
                computer: None,
            },
            notice: DosiItem::failure(
                item,
                &text!("Dosi could not confirm delivery. Check before sending again."),
            ),
        };
        let write = shared.outbox.answer(answer, review)?;
        conversation.clear_failure(item);
        out.snapshot = true;
        self.send_or_retry(write, out);
        Ok(None)
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn close_own_questions(&mut self, out: &mut Output) {
        if !self.ready() {
            return;
        }
        let Some(conversation) = self.conversation.as_mut() else {
            return;
        };
        for item in conversation.close_questions(true) {
            out.item(&item);
            self.write(item, out);
        }
    }

    pub(in crate::dosi) fn stop_remote(&mut self, out: &mut Output) -> bool {
        let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.live() && remote.stopping.is_none())
        else {
            return false;
        };
        remote.stopping = Some(Instant::now());
        let turn = remote.turn.clone();
        self.append(DosiRecord::Stop { turn: turn.clone() }, out);
        self.later(
            REMOTE_STOP,
            Message::Gone {
                generation: self.generation,
                turn,
            },
        );
        out.snapshot = true;
        true
    }

    pub(in crate::dosi) fn gone(&mut self, generation: u64, turn: &str, out: &mut Output) -> bool {
        if generation != self.generation
            || !self
                .remote
                .as_ref()
                .is_some_and(|remote| remote.turn == turn && !remote.live())
        {
            return false;
        }
        self.remote = None;
        out.snapshot = true;
        true
    }

    fn give_back(
        conversation: &mut Conversation,
        item: DosiItem,
        notice: DosiItem,
        out: &mut Output,
    ) -> Failed {
        conversation.show_failure(item.clone(), notice.clone());
        out.item(&notice);
        out.snapshot = true;
        Failed {
            conversation: conversation.id.clone(),
            item,
            notice,
        }
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn fail_queued(
        &mut self,
        queued: impl Iterator<Item = crate::dosi::DosiQueued>,
        reason: &crate::text::Text,
        out: &mut Output,
    ) {
        let failures = queued
            .filter_map(|message| {
                let voice = message.voice;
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
                let failed = Self::give_back(self.current(out), item, notice, out);
                voice.is_none().then_some(failed)
            })
            .collect();
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(&[], failures);
        }
    }

    pub(super) fn fail_requests(
        &mut self,
        turns: &[String],
        reason: crate::text::Text,
        out: &mut Output,
    ) {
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
            let notice = DosiItem::failure(turn, &reason);
            if let Some(item) = conversation.item(&ask.item).cloned() {
                let failed = Self::give_back(conversation, item, notice, out);
                failures.extend(ask.voice.is_none().then_some(failed));
            } else {
                conversation.place(notice.clone());
                out.item(&notice);
                out.snapshot = true;
            }
        }
        if let Log::Shared(shared) = &mut self.log {
            shared.outbox.fail(turns, failures);
        }
    }

    pub(super) fn drop_strangers(&mut self, out: &mut Output) {
        let Some(devices) = &self.devices else {
            return;
        };
        // A server receipt retires the outbox entry before the chosen
        // computer opens the turn. The ask still owns that waiting period.
        let removed = self
            .asks
            .iter()
            .filter(|ask| ask.state == Asked::Waiting && !devices.contains(&ask.computer.device))
            .map(|ask| ask.turn.clone())
            .collect::<Vec<_>>();
        let strangers = self
            .asks
            .iter()
            .filter(|ask| {
                ask.state == Asked::Waiting
                    && ask.computer.device == self.device
                    && !devices.contains(&ask.from)
            })
            .map(|ask| ask.turn.clone())
            .collect::<Vec<_>>();
        if !removed.is_empty() {
            self.fail_requests(
                &removed,
                text!("Choose one of your computers for Dosi."),
                out,
            );
        }
        for turn in strangers {
            self.withdrawn(&turn, out);
            self.settle_turn(&turn);
            self.append(DosiRecord::Stop { turn }, out);
        }
    }
}
