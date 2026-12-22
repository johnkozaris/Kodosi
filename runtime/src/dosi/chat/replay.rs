//! What follows from the records of the log, and from what this device still waits for.

use super::*;

impl Chat {
    pub(super) fn replay(&mut self, entries: Vec<DosiEntry>, restoring: bool) -> Vec<Heard> {
        let mut heard = Vec::new();
        for entry in entries {
            heard.extend(self.record(entry, restoring));
        }
        // Retire outgoing requests only against the final conversation in this batch.
        if let Some(mut current) = self.conversation.take() {
            self.arrive(&mut current, false);
            self.conversation = Some(current);
        }
        heard
    }

    fn record(&mut self, entry: DosiEntry, restoring: bool) -> Option<Heard> {
        let seen = Seen {
            sequence: entry.sequence,
            mine: entry.mine,
            restoring,
        };
        match entry.record {
            DosiRecord::Begin { conversation } => {
                let newer = self
                    .conversation
                    .as_ref()
                    .is_none_or(|current| current.id < conversation);
                if newer && !self.marks.below(&conversation) {
                    self.adopt(conversation.clone());
                }
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.confirmed = true;
                }
            }
            DosiRecord::Turn {
                conversation,
                turn,
                open,
                computer,
                at,
            } => {
                if self.belongs(&conversation) {
                    let writer = DosiComputer {
                        device: entry.device,
                        name: computer,
                    };
                    self.record_turn(turn, open, writer, at, seen);
                }
            }
            DosiRecord::Stop { turn } => {
                if let Some(shared) = &mut self.shared {
                    shared.outbox.stopped(&turn);
                }
                self.marks.settle(&turn);
                if !self.withdrawn(&turn) && !seen.mine {
                    return Some(Heard::Stopped(turn));
                }
            }
            DosiRecord::Item { conversation, item } => {
                if seen.mine {
                    self.confirm_answer(&conversation, &item);
                }
                if self.belongs(&conversation) {
                    let answered = self.record_item(item, seen, &entry.device);
                    return answered.map(Heard::Answered);
                }
            }
            DosiRecord::Ask {
                conversation,
                computer,
                context,
                voice,
                item,
            } => {
                if !self.belongs(&conversation) {
                    return None;
                }
                if seen.mine && self.devices.is_none() {
                    // A replay of our cached receipt cannot resolve a later failure.
                    self.retract(&item.turn);
                } else if seen.mine
                    && let Some(shared) = &mut self.shared
                    && shared.outbox.confirmed(&item.turn)
                {
                    self.asks
                        .retain(|ask| ask.turn != item.turn || ask.state != Asked::Failed);
                    if let Some(current) = &mut self.conversation {
                        current.clear_failure(&item.turn);
                    }
                }
                let from = entry.device;
                self.record_ask((computer, from), (context, voice), item, Some(seen));
            }
        }
        None
    }

    fn record_turn(&mut self, turn: String, open: bool, writer: DosiComputer, at: i64, seen: Seen) {
        if open {
            self.opened(&turn, (!seen.mine).then_some(seen.sequence));
            if !writer.device.is_empty()
                && (self.devices.is_none() || self.current_device(&writer.device))
            {
                self.last = Some(writer.clone());
            }
        }
        if seen.mine {
            return;
        }
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.taken_on(&turn, &writer.name);
        }
        if open {
            let device = Some(writer.device).filter(|device| self.current_device(device));
            self.remote_turn(turn, writer.name, device, at);
        } else if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.turn == turn)
        {
            self.remote = None;
            self.out.snapshot = true;
        }
    }

    /// Nobody takes the request any more. Says whether it still waited.
    pub(super) fn withdrawn(&mut self, turn: &str) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|ask| {
            ask.turn == turn && matches!(ask.state, Asked::Waiting | Asked::Withdrawing)
        }) else {
            return false;
        };
        ask.state = Asked::Withdrawn;
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.withdraw(turn);
        }
        self.marks.withdraw(turn);
        self.out.snapshot = true;
        true
    }

    /// The log has an answer from here, which counts from now on.
    pub(super) fn confirm_answer(&mut self, conversation: &str, item: &DosiItem) {
        let DosiBody::Question {
            answer: Some(choices),
            ..
        } = &item.body
        else {
            return;
        };
        if choices.is_empty() {
            return;
        }
        let Some(shared) = &mut self.shared else {
            return;
        };
        let recovered = shared.outbox.confirm_answer(conversation, &item.id);
        let Some(current) = self
            .conversation
            .as_mut()
            .filter(|chat| chat.id == conversation)
        else {
            return;
        };
        if recovered {
            current.clear_failure(&item.id);
        }
        // A write can be acknowledged across a sequence gap. After restart the
        // receipt is still authoritative even though the outbox is already empty.
        let confirmed = current.answer(&item.id, choices.clone());
        self.out.snapshot |= recovered || confirmed.is_ok();
        self.out.items.extend(confirmed);
    }

    fn record_item(&mut self, mut item: DosiItem, seen: Seen, writer: &str) -> Option<DosiItem> {
        if let Some(remote) = self
            .remote
            .as_mut()
            .filter(|remote| remote.turn == item.turn)
        {
            remote.last = remote.last.max(item.at);
        }
        if let Some(remote) = self.remote.as_mut() {
            remote.unfinished.retain(|known| known.id != item.id);
        }
        let trusted = self.current_device(writer) && !self.marks.answered(&item.id);
        let current = self.conversation.as_mut()?;
        if current.answered(&item.id) {
            return None;
        }
        if !seen.restoring && !seen.mine && current.mine(&item.id) {
            let DosiBody::Question {
                answer: Some(choices),
                ..
            } = item.body
            else {
                return None;
            };
            if !trusted {
                return None;
            }
            if choices.is_empty() {
                self.out.items.extend(current.close(&item.id));
                return None;
            }
            let answered = current.answer(&item.id, choices).ok()?;
            self.out.item(&answered);
            self.marks.answer(&answered.id);
            return Some(answered);
        }
        item.canvas_origin((!seen.mine).then_some(writer));
        self.upsert(item, seen, Delivery::Sent);
        None
    }

    pub(super) fn record_ask(
        &mut self,
        (computer, from): (DosiComputer, String),
        (context, voice): (Option<String>, Option<DosiVoice>),
        item: DosiItem,
        seen: Option<Seen>,
    ) {
        let DosiBody::Person { text, attachments } = &item.body else {
            return;
        };
        if !self.asks.iter().any(|ask| ask.turn == item.turn) {
            let state = if self.marks.withdrawn(&item.turn) {
                if let Some(conversation) = self.conversation.as_mut() {
                    conversation.withdraw(&item.turn);
                }
                Asked::Withdrawn
            } else if self.marks.settled(&item.turn) {
                Asked::Taken
            } else if self
                .shared
                .as_ref()
                .is_some_and(|shared| shared.outbox.stopping(&item.turn))
            {
                Asked::Withdrawing
            } else {
                Asked::Waiting
            };
            self.asks.push(Ask {
                turn: item.turn.clone(),
                item: item.id.clone(),
                computer,
                from,
                text: text.clone(),
                attachments: attachments.clone(),
                context,
                voice,
                state,
            });
            self.bound_asks();
            self.out.snapshot = true;
        }
        if let Some(seen) = seen {
            self.upsert(item, seen, Delivery::Waiting);
        } else if let Some(current) = self.conversation.as_mut() {
            self.out.item(&item);
            current.insert_local(item, Delivery::Waiting);
        }
    }

    fn upsert(&mut self, item: DosiItem, seen: Seen, delivery: Delivery) {
        let Some(current) = self.conversation.as_mut() else {
            return;
        };
        let id = (!seen.restoring).then(|| item.id.clone());
        if current.upsert(item, seen.sequence, seen.mine, seen.restoring, delivery)
            && let Some(item) = id.and_then(|id| current.item(&id))
        {
            self.out.item(item);
        }
    }

    fn belongs(&mut self, conversation: &str) -> bool {
        match &self.conversation {
            Some(current) if current.id == conversation => true,
            Some(current) if current.confirmed || current.id.as_str() > conversation => false,
            _ if self.marks.below(conversation) => false,
            _ => {
                self.adopt(conversation.to_owned());
                true
            }
        }
    }

    fn adopt(&mut self, id: String) {
        self.leave();
        let started = conversation::time_of(&id).unwrap_or_else(conversation::now);
        self.conversation = Some(Conversation::new(id, started));
        self.out.snapshot = true;
    }

    fn remote_turn(&mut self, turn: String, computer: String, device: Option<String>, at: i64) {
        let remote = self.remote.take().filter(|remote| remote.turn == turn);
        let mut remote = remote.unwrap_or_else(|| Remote {
            turn,
            computer,
            device,
            last: at,
            stopping: None,
            unfinished: Vec::new(),
        });
        remote.last = remote.last.max(at);
        self.remote = Some(remote).filter(|remote| remote.left().is_some());
        self.out.snapshot = true;
    }

    fn bound_asks(&mut self) {
        while self.asks.len() > MAX_ASKS {
            let done = self
                .asks
                .iter()
                .position(|ask| !matches!(ask.state, Asked::Waiting | Asked::Withdrawing))
                .unwrap_or(0);
            self.asks.remove(done);
        }
    }
}
