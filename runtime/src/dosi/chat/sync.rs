//! The log of the conversation, which all devices of a person share.

use super::*;

impl Chat {
    pub(in crate::dosi) fn write(&mut self, item: DosiItem) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        self.append(DosiRecord::Item {
            conversation: conversation.id.clone(),
            item: DosiItem {
                computer: None,
                ..item
            },
        });
    }

    pub(in crate::dosi) fn append(&mut self, record: DosiRecord) {
        if let Err(error) = self.try_append(record) {
            tracing::warn!(%error, "Dosi could not queue a conversation update");
        }
    }

    pub(super) fn try_append(&mut self, record: DosiRecord) -> Result<()> {
        if let Some(shared) = &mut self.shared {
            return shared.push(record);
        }
        let sequence = self.next;
        self.next += 1;
        self.own(sequence, record);
        Ok(())
    }

    /// A record from here is the next one of the log.
    fn own(&mut self, sequence: u64, record: DosiRecord) {
        let entry = DosiEntry {
            sequence,
            mine: true,
            device: self.device.clone(),
            record,
        };
        self.store.append(self.book(), std::slice::from_ref(&entry));
        let delivery = match entry.record {
            DosiRecord::Ask { .. } => Delivery::Waiting,
            _ => Delivery::Sent,
        };
        match entry.record {
            DosiRecord::Item { conversation, item }
            | DosiRecord::Ask {
                conversation, item, ..
            } => {
                if let Some(current) = self
                    .conversation
                    .as_mut()
                    .filter(|current| current.id == conversation)
                {
                    current.upsert(item, sequence, true, false, delivery);
                }
            }
            DosiRecord::Turn {
                open: true,
                computer,
                ..
            } if self.shared.is_some() => {
                self.last = Some(DosiComputer {
                    device: self.device.clone(),
                    name: computer,
                });
            }
            DosiRecord::Begin { .. } | DosiRecord::Turn { .. } | DosiRecord::Stop { .. } => {}
        }
    }

    /// The log on the server changed, up to `sequence` if the server says so.
    pub(crate) fn nudge(&mut self, sequence: Option<u64>) {
        if let Some(shared) = &mut self.shared {
            shared.hear(sequence);
        }
    }

    /// Tries again now what did not work, for instance because the person does something.
    pub(crate) fn retry_now(&mut self) {
        if let Some(shared) = &mut self.shared {
            shared.resume();
        }
    }

    /// The server gets a rest after something failed.
    #[cfg(feature = "host")]
    pub(in crate::dosi) fn server_rests(&mut self) -> bool {
        self.shared.as_mut().is_some_and(Shared::rests)
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn pause(&mut self) {
        if let Some(shared) = &mut self.shared {
            shared.pause();
        }
    }

    pub(super) fn next_write(&mut self) -> Option<DosiRecord> {
        let shared = self.shared.as_mut()?;
        if shared.rests() {
            return None;
        }
        shared.outbox.next().unwrap_or_else(|error| {
            tracing::warn!(%error, "Dosi could not mark an outgoing message for delivery");
            shared.pause();
            None
        })
    }

    pub(super) fn next_read(&mut self) -> Option<u64> {
        let shared = self.shared.as_mut()?;
        if shared.rests() || !shared.wants_read() {
            return None;
        }
        if shared.replacing
            && let Err(error) = self.store.archive(shared.account.user)
        {
            self.storage_failed(&error);
            return None;
        }
        Some(shared.read())
    }

    fn storage_failed(&mut self, error: &std::io::Error) {
        tracing::warn!(%error, "Dosi could not replace its saved conversation");
        if let Some(shared) = &mut self.shared {
            self.out.snapshot |=
                shared.read_failed(text!("Can't save this chat on this device. Trying again…"));
        }
    }

    /// The server answered the write of `take`, which `generation` belongs to.
    pub(crate) fn written(&mut self, generation: u64, result: network::Result<u64>) {
        let current = generation == self.generation;
        let Some(shared) = self.shared.as_mut().filter(|_| current) else {
            return;
        };
        let sequence = match result {
            Ok(sequence) => sequence,
            Err(error) => return self.refused(&error),
        };
        let record = shared.outbox.written();
        let next = shared.written(sequence);
        let Some(record) = record else {
            return;
        };
        match &record {
            DosiRecord::Stop { turn } => {
                self.marks.settle(turn);
                self.withdrawn(turn);
            }
            DosiRecord::Item { conversation, item } => self.confirm_answer(conversation, item),
            _ => {}
        }
        if next {
            self.own(sequence, record);
        }
    }

    fn refused(&mut self, error: &network::Error) {
        let Some(shared) = &mut self.shared else {
            return;
        };
        let retry = !error.never_taken();
        if retry {
            shared.pause();
        }
        let Some(record) = shared.outbox.refused(retry) else {
            return;
        };
        let reason = error.dosi_text(text!("Dosi couldn't save this message."));
        let question = record.answer_id().map(str::to_owned);
        match record {
            DosiRecord::Ask { item, .. } => self.fail_requests(&[item.turn], &reason),
            DosiRecord::Item { conversation, item } => {
                self.out.snapshot |= question.is_some();
                let current = self.conversation.as_mut();
                let Some(current) = current.filter(|current| current.id == conversation) else {
                    return;
                };
                if let Some(question) = question {
                    let mut failures = shared.outbox.failures();
                    if let Some(failed) = failures.find(|failed| failed.item.turn == question) {
                        current.show_failure(failed.item.clone(), failed.notice.clone());
                        self.out.item(&failed.notice);
                    }
                } else if matches!(item.body, DosiBody::Text { .. }) {
                    let notice = DosiItem::failure(&item.turn, &reason);
                    current.place(notice.clone());
                    self.out.item(&notice);
                    self.write(notice);
                }
            }
            DosiRecord::Stop { turn } => {
                let mut asks = self.asks.iter_mut();
                if let Some(ask) =
                    asks.find(|ask| ask.turn == turn && ask.state == Asked::Withdrawing)
                {
                    ask.state = Asked::Waiting;
                    self.out.snapshot = true;
                }
            }
            DosiRecord::Begin { .. } | DosiRecord::Turn { .. } => {}
        }
    }

    /// The server answered the read of `take`, which `generation` belongs to. Says what concerns
    /// the turns of this computer, unless nothing was read.
    pub(crate) fn synced(
        &mut self,
        generation: u64,
        result: network::Result<DosiLog>,
    ) -> Option<Vec<Heard>> {
        let current = generation == self.generation;
        let shared = self.shared.as_mut().filter(|_| current)?;
        let mut log = match result {
            Ok(log) => log,
            Err(error) => {
                tracing::debug!(%error, "Dosi's conversation waits for the server");
                let problem = if self
                    .conversation
                    .as_ref()
                    .is_some_and(|chat| chat.items().next().is_some())
                {
                    text!("Can't load new messages. Trying again…")
                } else {
                    text!("Can't load this chat. Trying again…")
                };
                self.out.snapshot |= shared.read_failed(error.dosi_text(problem));
                return None;
            }
        };
        self.out.snapshot = true;
        if log.reset {
            self.generation += 1;
            shared.reset();
            self.devices = None;
            self.remote = None;
            return None;
        }
        let restoring = shared.synced().is_none();
        let known = shared.synced().unwrap_or_default();
        let replacing = shared.replacing;
        let devices =
            Some(std::mem::take(&mut log.devices)).filter(|devices| devices.contains(&self.device));
        log.entries.retain(|entry| {
            entry.sequence > known
                && (entry.mine
                    || devices
                        .as_ref()
                        .is_some_and(|set| set.contains(&entry.device))
                    || !matches!(
                        entry.record,
                        DosiRecord::Ask { .. } | DosiRecord::Item { .. }
                    ))
        });
        let user = shared.account.user;
        if replacing {
            if let Err(error) = self.store.replace(user, &log.entries) {
                self.storage_failed(&error);
                return None;
            }
            self.leave();
            self.last = None;
        } else {
            self.store.append(Book::Shared(user), &log.entries);
        }
        if let Some(shared) = &mut self.shared {
            shared.read_to(log.sequence);
        }
        self.devices = devices;
        if self
            .last
            .as_ref()
            .is_some_and(|last| !self.current_device(&last.device))
        {
            self.last = None;
        }
        if replacing {
            self.restore_requests();
        }
        let heard = self.replay(log.entries, restoring);
        self.drop_strangers();
        self.recover();
        Some(heard)
    }

    /// The log tells what of an earlier run arrived, so the rest can go.
    fn recover(&mut self) {
        let begin = self
            .conversation
            .as_ref()
            .filter(|current| !current.confirmed)
            .map(|current| current.id.clone());
        let outbox = self.shared.as_mut().map(|shared| &mut shared.outbox);
        if let Some(outbox) = outbox.filter(|outbox| outbox.recovering())
            && let Some(turn) = outbox.recovered(begin)
        {
            self.fail_requests(
                &[turn],
                &text!("Dosi could not confirm delivery. Check before sending again."),
            );
        }
    }
}
