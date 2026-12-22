//! The log of the conversation, which all devices of a person share.

use super::*;

impl Chat {
    pub(in crate::dosi) fn write(&mut self, item: DosiItem, out: &mut Output) {
        let Some(conversation) = &self.conversation else {
            return;
        };
        let record = DosiRecord::Item {
            conversation: conversation.id.clone(),
            item: DosiItem {
                computer: None,
                ..item
            },
        };
        self.append(record, out);
    }

    pub(in crate::dosi) fn append(&mut self, record: DosiRecord, out: &mut Output) {
        if let Err(error) = self.try_append(record, out) {
            tracing::warn!(%error, "Dosi could not queue a conversation update");
        }
    }

    pub(super) fn try_append(&mut self, record: DosiRecord, out: &mut Output) -> Result<()> {
        match &mut self.log {
            Log::Local { next } => {
                let entry = DosiEntry {
                    sequence: *next,
                    mine: true,
                    device: String::new(),
                    record,
                };
                *next += 1;
                self.store.append(Book::Local, std::slice::from_ref(&entry));
                self.settle(entry);
            }
            Log::Shared(shared) => {
                if let Some(record) = shared.push(record)? {
                    out.write = Some(record);
                }
            }
        }
        Ok(())
    }

    pub(super) fn settle(&mut self, entry: DosiEntry) {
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
                    current.upsert(item, entry.sequence, true, false, delivery);
                }
            }
            DosiRecord::Turn {
                open: true,
                computer,
                ..
            } => {
                if !self.device.is_empty() {
                    self.last = Some(DosiComputer {
                        device: self.device.clone(),
                        name: computer,
                    });
                }
            }
            DosiRecord::Begin { .. } | DosiRecord::Turn { .. } | DosiRecord::Stop { .. } => {}
        }
    }

    pub(in crate::dosi) fn request_sync(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            let after = shared.sync();
            self.read(after, out);
        }
    }

    pub(crate) fn nudge(&mut self, sequence: Option<u64>, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            let after = shared.hear(sequence);
            self.read(after, out);
        }
    }

    fn read(&mut self, after: Option<u64>, out: &mut Output) {
        let Some(after) = after else {
            return;
        };
        if let Log::Shared(shared) = &self.log
            && shared.replacing
            && let Err(error) = self.store.archive(shared.user)
        {
            self.storage_failed(&error, out);
            return;
        }
        out.sync = Some(after);
    }

    fn storage_failed(&mut self, error: &std::io::Error, out: &mut Output) {
        tracing::warn!(%error, "Dosi could not replace its saved conversation");
        if let Log::Shared(shared) = &mut self.log {
            out.snapshot |=
                shared.sync_failed(text!("Can't save this chat on this device. Trying again…"));
            self.retry_later();
        }
    }

    fn retry_later(&mut self) {
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let delay = shared.backoff();
        self.later(
            delay,
            Message::Retry {
                generation: self.generation,
            },
        );
    }

    pub(super) fn send_or_retry(&mut self, record: Option<DosiRecord>, out: &mut Output) {
        if let Some(record) = record {
            out.write = Some(record);
        } else if matches!(&self.log, Log::Shared(shared) if shared.outbox.retrying()) {
            self.retry_later();
        }
    }

    pub(crate) fn retry_now(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            shared.hurry();
        }
        self.retry(self.generation, out);
    }

    pub(in crate::dosi) fn retry(&mut self, generation: u64, out: &mut Output) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let again = shared.retry();
        self.send_or_retry(again.write, out);
        self.read(again.sync, out);
        #[cfg(feature = "host")]
        out.saves.extend(again.saves);
    }

    pub(in crate::dosi) fn written(
        &mut self,
        generation: u64,
        result: std::result::Result<u64, Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        match result {
            Ok(sequence) => {
                let written = shared.written(sequence);
                let book = Book::Shared(shared.user);
                self.send_or_retry(written.write, out);
                self.read(written.sync, out);
                if let Some(DosiRecord::Stop { turn }) = &written.record {
                    self.settle_turn(turn);
                    self.withdrawn(turn, out);
                }
                if let Some(DosiRecord::Item { conversation, item }) = &written.record {
                    self.confirm_answer(conversation, item, out);
                }
                if let Some(record) = written.record.filter(|_| written.follows) {
                    let entry = DosiEntry {
                        sequence,
                        mine: true,
                        device: self.device.clone(),
                        record,
                    };
                    self.store.append(book, std::slice::from_ref(&entry));
                    self.settle(entry);
                }
            }
            Err(failure) => {
                match shared.outbox.rejected(failure.retry) {
                    Some(DosiRecord::Ask { item, .. }) => {
                        self.fail_requests(&[item.turn], failure.message, out);
                    }
                    Some(ref record) if let Some(id) = record.answer_id() => {
                        if let Some(failed) = shared.outbox.failures().find(|f| f.item.turn == id)
                            && let Some(current) = self
                                .conversation
                                .as_mut()
                                .filter(|chat| chat.id == failed.conversation)
                        {
                            current.show_failure(failed.item.clone(), failed.notice.clone());
                            out.item(&failed.notice);
                        }
                        out.snapshot = true;
                    }
                    Some(DosiRecord::Item { conversation, item })
                        if matches!(item.body, DosiBody::Text { .. })
                            && let Some(current) = self
                                .conversation
                                .as_mut()
                                .filter(|current| current.id == conversation) =>
                    {
                        let notice = DosiItem::failure(&item.turn, &failure.message);
                        current.place(notice.clone());
                        out.item(&notice);
                        self.write(notice, out);
                    }
                    Some(DosiRecord::Stop { turn }) => {
                        if let Some(ask) = self
                            .asks
                            .iter_mut()
                            .find(|ask| ask.turn == turn && ask.state == Asked::Withdrawing)
                        {
                            ask.state = Asked::Waiting;
                            out.snapshot = true;
                        }
                    }
                    _ => {}
                }
                if let Log::Shared(shared) = &mut self.log {
                    let write = (!shared.outbox.retrying())
                        .then(|| shared.outbox.next())
                        .flatten();
                    self.send_or_retry(write, out);
                }
            }
        }
    }

    pub(in crate::dosi) fn synced(
        &mut self,
        generation: u64,
        result: network::Result<DosiLog>,
        out: &mut Output,
    ) -> Option<Synced> {
        if generation != self.generation {
            return None;
        }
        let Log::Shared(shared) = &mut self.log else {
            return None;
        };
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
                out.snapshot |= shared.sync_failed(error.dosi_text(problem));
                self.retry_later();
                return None;
            }
        };
        if log.reset {
            self.generation += 1;
            shared.reset();
            self.devices = None;
            self.remote = None;
            out.snapshot = true;
            self.request_sync(out);
            return Some(Synced {
                heard: vec![Heard::RecordsLost],
                files: PerFile::default(),
            });
        }
        let restoring = shared.synced().is_none();
        let previous = self.conversation.as_ref().map(|current| current.id.clone());
        let known = shared.synced().unwrap_or_default();
        let replacing = shared.replacing;
        let devices = std::mem::take(&mut log.devices);
        let devices = Some(devices).filter(|devices| devices.contains(&self.device));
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
        if replacing {
            if let Err(error) = self.store.replace(shared.user, &log.entries) {
                self.storage_failed(&error, out);
                return None;
            }
            self.leave();
            self.last = None;
        } else {
            self.store.append(Book::Shared(shared.user), &log.entries);
        }
        let Log::Shared(shared) = &mut self.log else {
            return None;
        };
        #[cfg(feature = "host")]
        let missing = shared.workspace(&mut log);
        let again = shared.synced_to(log.sequence);
        #[cfg(feature = "host")]
        if replacing {
            self.resume_workspace(out);
        }
        self.devices = devices;
        if self
            .last
            .as_ref()
            .is_some_and(|last| !self.current_device(&last.device))
        {
            self.last = None;
        }
        let heard = self.hold(|chat| {
            let mut heard = Vec::new();
            if replacing {
                chat.restore_requests(out);
            }
            #[cfg(feature = "host")]
            heard.extend(missing.into_iter().map(Heard::Missing));
            chat.replay(log.entries, restoring, out, &mut heard);
            // A first sync can replay several earlier conversations. Only a
            // switch away from one already on screen retires local work.
            if previous.is_some_and(|id| {
                chat.conversation
                    .as_ref()
                    .is_none_or(|current| current.id != id)
            }) {
                heard.retain(|event| !matches!(event, Heard::Answered(_) | Heard::Stopped(_)));
                heard.push(Heard::ConversationReplaced);
            }
            heard
        });
        self.drop_strangers(out);
        if let Log::Shared(shared) = &mut self.log
            && shared.outbox.recovering()
        {
            let begin = self
                .conversation
                .as_ref()
                .filter(|current| !current.confirmed)
                .map(|current| current.id.clone());
            if let Some(turn) = shared.outbox.recovered(begin) {
                self.fail_requests(
                    &[turn],
                    text!("Dosi could not confirm delivery. Check before sending again."),
                    out,
                );
            }
            if let Log::Shared(shared) = &mut self.log {
                let write = shared.outbox.next();
                self.send_or_retry(write, out);
            }
        }
        if again {
            self.request_sync(out);
        }
        out.snapshot = true;
        Some(Synced {
            heard,
            files: log.files,
        })
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn resume_workspace(&mut self, out: &mut Output) {
        if let Log::Shared(shared) = &mut self.log {
            out.saves.extend(shared.workspace_saves());
        }
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn workspace_problem(&self, file: DosiFile) -> Option<crate::text::Text> {
        match &self.log {
            Log::Shared(shared) => shared.problem(file),
            Log::Local { .. } => None,
        }
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn save(
        &mut self,
        edit: WorkspaceEdit,
        from_settings: bool,
        out: &mut Output,
    ) -> std::io::Result<()> {
        if let Log::Shared(shared) = &mut self.log {
            let problem = shared.problem(edit.file).is_some();
            out.saves.extend(shared.save(edit, from_settings)?);
            out.snapshot |= problem;
        }
        Ok(())
    }

    #[cfg(feature = "host")]
    pub(in crate::dosi) fn saved(
        &mut self,
        generation: u64,
        edit: &WorkspaceEdit,
        result: std::result::Result<WorkspaceResult, Failure>,
        out: &mut Output,
    ) {
        if generation != self.generation {
            return;
        }
        let Log::Shared(shared) = &mut self.log else {
            return;
        };
        let retry = result.as_ref().is_err_and(|failure| failure.retry);
        if let Err(failure) = &result
            && !retry
        {
            tracing::warn!(message = %failure.message, file = edit.file.name(), "Dosi's file was not shared");
        }
        out.saves.extend(shared.saved(edit, result));
        out.snapshot |= shared.problem(edit.file).is_some();
        if retry {
            self.retry_later();
        }
    }
}
