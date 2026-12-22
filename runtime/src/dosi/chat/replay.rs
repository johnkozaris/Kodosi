//! Apply confirmed log entries and reconcile them with in-flight local requests.
use super::*;

impl Chat {
    pub(super) fn replay(
        &mut self,
        entries: Vec<DosiEntry>,
        restoring: bool,
        out: &mut Output,
        heard: &mut Vec<Heard>,
    ) {
        for entry in entries {
            self.record(entry, restoring, out, heard);
        }
        // Retire outgoing requests only against the final conversation in this batch.
        if let Some(mut current) = self.conversation.take() {
            self.arrive(&mut current, false, out);
            self.conversation = Some(current);
        }
    }

    fn record(
        &mut self,
        entry: DosiEntry,
        restoring: bool,
        out: &mut Output,
        heard: &mut Vec<Heard>,
    ) {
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
                    self.adopt(conversation.clone(), out);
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
                if self.belongs(&conversation, out) {
                    let writer = DosiComputer {
                        device: entry.device,
                        name: computer,
                    };
                    self.record_turn(turn, open, writer, at, seen, out);
                }
            }
            DosiRecord::Stop { turn } => {
                if let Log::Shared(shared) = &mut self.log {
                    shared.outbox.stopped(&turn);
                }
                self.settle_turn(&turn);
                if !self.withdrawn(&turn, out) && !seen.mine {
                    heard.push(Heard::Stopped(turn));
                }
            }
            DosiRecord::Item { conversation, item } => {
                if seen.mine {
                    self.confirm_answer(&conversation, &item, out);
                }
                if self.belongs(&conversation, out)
                    && let Some(answered) = self.record_item(item, seen, &entry.device, out)
                {
                    heard.push(Heard::Answered(answered));
                }
            }
            DosiRecord::Ask {
                conversation,
                computer,
                context,
                voice,
                item,
            } => {
                if !self.belongs(&conversation, out) {
                    return;
                }
                if seen.mine && self.devices.is_none() {
                    // A replay of our cached receipt cannot resolve a later failure.
                    self.retract(&item.turn);
                } else if seen.mine
                    && let Log::Shared(shared) = &mut self.log
                    && shared.outbox.confirmed(&item.turn)
                {
                    self.asks
                        .retain(|ask| ask.turn != item.turn || ask.state != Asked::Failed);
                    if let Some(current) = &mut self.conversation {
                        current.clear_failure(&item.turn);
                    }
                }
                self.record_ask(
                    (computer, entry.device),
                    (context, voice),
                    item,
                    Some(seen),
                    out,
                );
            }
        }
    }

    fn record_turn(
        &mut self,
        turn: String,
        open: bool,
        writer: DosiComputer,
        at: i64,
        seen: Seen,
        out: &mut Output,
    ) {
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
            self.remote_turn(turn, writer.name, device, at, out);
        } else if self
            .remote
            .as_ref()
            .is_some_and(|remote| remote.turn == turn)
        {
            self.remote = None;
            out.snapshot = true;
        }
    }

    pub(super) fn withdrawn(&mut self, turn: &str, out: &mut Output) -> bool {
        let Some(ask) = self.asks.iter_mut().find(|ask| {
            ask.turn == turn && matches!(ask.state, Asked::Waiting | Asked::Withdrawing)
        }) else {
            return false;
        };
        ask.state = Asked::Withdrawn;
        if let Some(conversation) = self.conversation.as_mut() {
            conversation.withdraw(turn);
        }
        if self.marks.withdraw(turn) {
            self.marked();
        }
        out.snapshot = true;
        true
    }

    pub(super) fn confirm_answer(&mut self, conversation: &str, item: &DosiItem, out: &mut Output) {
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
        let Log::Shared(shared) = &mut self.log else {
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
            out.snapshot = true;
        }
        // A write can be acknowledged across a sequence gap. After restart the
        // receipt is still authoritative even though the outbox is already empty.
        if !current.mine(&item.id)
            && let Ok(confirmed) = current.answer(&item.id, choices.clone())
        {
            out.item(&confirmed);
        }
    }

    fn record_item(
        &mut self,
        mut item: DosiItem,
        seen: Seen,
        writer: &str,
        out: &mut Output,
    ) -> Option<DosiItem> {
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
                if let Some(closed) = current.close(&item.id) {
                    out.item(&closed);
                }
                return None;
            }
            let answered = current.answer(&item.id, choices).ok()?;
            out.item(&answered);
            if self.marks.answer(&answered.id) {
                self.marked();
            }
            return Some(answered);
        }
        item.canvas_origin((!seen.mine).then_some(writer));
        self.upsert(item, seen, Delivery::Sent, out);
        None
    }

    pub(super) fn record_ask(
        &mut self,
        (computer, from): (DosiComputer, String),
        (context, voice): (Option<String>, Option<DosiVoice>),
        item: DosiItem,
        seen: Option<Seen>,
        out: &mut Output,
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
            } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.stopping(&item.turn))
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
            out.snapshot = true;
        }
        if let Some(seen) = seen {
            self.upsert(item, seen, Delivery::Waiting, out);
        } else if let Some(current) = self.conversation.as_mut() {
            current.insert_local(item.clone(), Delivery::Waiting);
            out.item(&item);
        }
    }

    fn upsert(&mut self, item: DosiItem, seen: Seen, delivery: Delivery, out: &mut Output) {
        let Some(current) = self.conversation.as_mut() else {
            return;
        };
        let id = (!seen.restoring).then(|| item.id.clone());
        if current.upsert(item, seen.sequence, seen.mine, seen.restoring, delivery)
            && let Some(item) = id.and_then(|id| current.item(&id))
        {
            out.item(item);
        }
    }

    fn belongs(&mut self, conversation: &str, out: &mut Output) -> bool {
        match &self.conversation {
            Some(current) if current.id == conversation => true,
            Some(current) if current.confirmed || current.id.as_str() > conversation => false,
            _ if self.marks.below(conversation) => false,
            _ => {
                self.adopt(conversation.to_owned(), out);
                true
            }
        }
    }

    fn adopt(&mut self, id: String, out: &mut Output) {
        self.leave();
        let started = conversation::time_of(&id).unwrap_or_else(conversation::now);
        self.conversation = Some(Conversation::new(id, started));
        out.snapshot = true;
    }

    fn remote_turn(
        &mut self,
        turn: String,
        computer: String,
        device: Option<String>,
        at: i64,
        out: &mut Output,
    ) {
        match self.remote.as_mut().filter(|remote| remote.turn == turn) {
            Some(remote) => remote.last = remote.last.max(at),
            None => {
                self.remote = Some(Remote {
                    turn: turn.clone(),
                    computer,
                    device,
                    last: at,
                    stopping: None,
                    unfinished: Vec::new(),
                });
            }
        }
        let left = self
            .remote
            .as_ref()
            .filter(|remote| remote.live())
            .map(|remote| REMOTE_LIFE - (conversation::now() - remote.last));
        match left {
            Some(left) => {
                let wait = Duration::from_millis(u64::try_from(left).unwrap_or_default())
                    + Duration::from_secs(1);
                self.later(
                    wait,
                    Message::Gone {
                        generation: self.generation,
                        turn,
                    },
                );
            }
            None => self.remote = None,
        }
        out.snapshot = true;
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
