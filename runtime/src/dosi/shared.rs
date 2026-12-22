use std::time::Duration;

use uuid::Uuid;

use super::{
    DosiBody, DosiRecord, MAX_MESSAGE_BYTES,
    conversation::{MAX_TEXT_BYTES, clip},
    outbox::Outbox,
    store::Store,
};
#[cfg(feature = "host")]
use super::{
    DosiFile, Failure, SharedText, WorkspaceEdit, WorkspaceResult, WorkspaceWrite, store::Book,
};
use crate::network::Backoff;

const REASONING_BYTES: usize = 8 * 1024;
const TOOL_BYTES: usize = 4 * 1024;

#[cfg(feature = "host")]
enum SaveProblem {
    Conflict,
    Rejected(crate::text::Text),
}

#[cfg(feature = "host")]
struct PendingSave {
    path: std::path::PathBuf,
    base: String,
    sending: Option<String>,
    latest: Option<WorkspaceWrite>,
    confirmed: u64,
    problem: Option<SaveProblem>,
}

#[cfg(feature = "host")]
impl WorkspaceWrite {
    fn persist(&self, path: &std::path::Path) -> std::io::Result<()> {
        kodosi_os::fs::write_private_queue(path, &serde_json::to_vec(self)?)
    }
}

#[cfg(feature = "host")]
impl PendingSave {
    fn open(store: &Store, user: Uuid, local: WorkspaceEdit) -> Self {
        let path = store.pending_file(user, &local);
        let latest = crate::runtime::saver::read_json::<WorkspaceWrite>(
            &path,
            6 * super::MAX_INSTRUCTIONS_BYTES + 1024,
        )
        .ok()
        .filter(|write| std::mem::discriminant(&write.edit) == std::mem::discriminant(&local));
        Self {
            path,
            base: WorkspaceWrite::fingerprint(local.text()),
            sending: None,
            latest,
            confirmed: 0,
            problem: None,
        }
    }

    fn stage(&mut self, edit: WorkspaceEdit, from_settings: bool) -> std::io::Result<()> {
        // A newer edit may supersede an outstanding write whose answer never arrives.
        let conflict = matches!(self.problem, Some(SaveProblem::Conflict));
        let pending = self.latest.as_ref().filter(|_| !from_settings || !conflict);
        let write = WorkspaceWrite {
            edit,
            base: pending.map_or_else(|| self.base.clone(), |p| p.base.clone()),
            previous: self.sending.clone().or_else(|| {
                pending.map(|p| {
                    p.previous
                        .clone()
                        .unwrap_or_else(|| WorkspaceWrite::fingerprint(p.edit.text()))
                })
            }),
        };
        write.persist(&self.path)?;
        self.latest = Some(write);
        if from_settings || !conflict {
            self.problem = None;
        }
        Ok(())
    }

    fn next(&mut self) -> Option<WorkspaceWrite> {
        if self.sending.is_some() || self.problem.is_some() {
            return None;
        }
        let write = self.latest.as_ref()?;
        self.sending = Some(WorkspaceWrite::fingerprint(write.edit.text()));
        Some(write.clone())
    }

    fn saved(
        &mut self,
        edit: WorkspaceEdit,
        result: Result<WorkspaceResult, Failure>,
    ) -> Option<WorkspaceWrite> {
        self.sending = None;
        match result {
            Ok(WorkspaceResult::Confirmed(sequence)) => {
                self.confirmed = sequence;
                self.base = WorkspaceWrite::fingerprint(edit.text());
                if let Some(write) = &mut self.latest
                    && write.edit != edit
                {
                    write.base.clone_from(&self.base);
                    write.previous = None;
                    // The next write may arrive even if we never see its reply.
                    if let Err(error) = write.persist(&self.path) {
                        tracing::warn!(%error, "Dosi's pending workspace edit could not be updated");
                        self.problem = Some(SaveProblem::Rejected(text!(
                            "{name} could not be saved.",
                            name = edit.file().name()
                        )));
                        return None;
                    }
                    return self.next();
                }
                self.latest = None;
                if let Err(error) = std::fs::remove_file(&self.path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    tracing::warn!(%error, "could not retire Dosi's saved workspace edit");
                }
            }
            Ok(WorkspaceResult::Changed(current)) => {
                self.base = current;
                self.problem = Some(SaveProblem::Conflict);
            }
            Err(failure) if !failure.retry => {
                if self.latest.as_ref().is_some_and(|write| write.edit != edit) {
                    return self.next();
                }
                self.problem = Some(SaveProblem::Rejected(failure.message));
            }
            Err(_) => {}
        }
        None
    }

    fn receive(&mut self, text: Option<SharedText>, sequence: u64) -> Option<SharedText> {
        let text = text?;
        if self.latest.is_some() || sequence < self.confirmed {
            return None;
        }
        self.base = WorkspaceWrite::fingerprint(text.text.as_deref());
        Some(text)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reading {
    Idle,
    Running,
    Again,
    Wanted,
}

pub(super) struct Written {
    pub record: Option<DosiRecord>,
    pub follows: bool,
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
}

pub(super) struct Again {
    pub write: Option<DosiRecord>,
    pub sync: Option<u64>,
    #[cfg(feature = "host")]
    pub saves: [Option<WorkspaceWrite>; 2],
}

pub(super) struct Shared {
    pub user: Uuid,
    #[cfg_attr(
        not(feature = "host"),
        expect(dead_code, reason = "only a host writes turns")
    )]
    pub computer: String,
    synced: Option<u64>,
    pub sync_problem: Option<crate::text::Text>,
    heard: u64,
    reading: Reading,
    pub outbox: Outbox,
    #[cfg(feature = "host")]
    instructions: PendingSave,
    #[cfg(feature = "host")]
    memory: PendingSave,
    pub replacing: bool,
    backoff: Backoff,
}

impl Shared {
    pub(super) fn new(
        user: Uuid,
        computer: String,
        synced: Option<u64>,
        store: &Store,
        device: &str,
    ) -> Self {
        Self {
            user,
            computer,
            synced,
            sync_problem: None,
            heard: 0,
            reading: Reading::Idle,
            outbox: store.outbox(user, device),
            #[cfg(feature = "host")]
            instructions: PendingSave::open(
                store,
                user,
                WorkspaceEdit::Instructions(store.instructions()),
            ),
            #[cfg(feature = "host")]
            memory: PendingSave::open(
                store,
                user,
                WorkspaceEdit::Memory(store.memory(Book::Shared(user))),
            ),
            replacing: false,
            backoff: Backoff::new(),
        }
    }

    pub(super) const fn synced(&self) -> Option<u64> {
        self.synced
    }

    pub(super) fn begin_with(
        &mut self,
        id: String,
        record: DosiRecord,
    ) -> crate::Result<Option<DosiRecord>> {
        self.outbox.begin_with(id, fit(record))
    }

    pub(super) fn push(&mut self, record: DosiRecord) -> crate::Result<Option<DosiRecord>> {
        self.outbox.push(fit(record))
    }

    pub(super) fn written(&mut self, sequence: u64) -> Written {
        self.backoff.worked();
        let record = self.outbox.complete();
        let follows = self.synced.is_some_and(|synced| synced + 1 == sequence);
        if follows {
            self.synced = Some(sequence);
        }
        self.heard = self.heard.max(sequence);
        let write = self.outbox.next();
        Written {
            record,
            follows,
            write,
            sync: self.needs_sync().then(|| self.sync()).flatten(),
        }
    }

    fn needs_sync(&self) -> bool {
        self.synced
            .is_none_or(|synced| !self.outbox.writing() && self.heard > synced)
    }

    pub(super) fn hear(&mut self, sequence: Option<u64>) -> Option<u64> {
        let Some(sequence) = sequence else {
            return self.sync();
        };
        self.heard = self.heard.max(sequence);
        self.needs_sync().then(|| self.sync()).flatten()
    }

    pub(super) fn sync(&mut self) -> Option<u64> {
        if matches!(self.reading, Reading::Running | Reading::Again) {
            self.reading = Reading::Again;
            return None;
        }
        self.reading = Reading::Running;
        Some(self.synced.unwrap_or_default())
    }

    pub(super) fn synced_to(&mut self, sequence: u64) -> bool {
        let again = self.reading == Reading::Again;
        self.reading = Reading::Idle;
        self.backoff.worked();
        self.sync_problem = None;
        self.replacing = false;
        self.synced = Some(self.synced.unwrap_or_default().max(sequence));
        again
    }

    pub(super) fn sync_failed(&mut self, problem: crate::text::Text) -> bool {
        self.reading = Reading::Wanted;
        if self.sync_problem.as_ref() == Some(&problem) {
            return false;
        }
        self.sync_problem = Some(problem);
        true
    }

    pub(super) fn reset(&mut self) {
        self.synced = None;
        self.heard = 0;
        self.replacing = true;
        self.reading = Reading::Idle;
        self.outbox.reset();
        #[cfg(feature = "host")]
        {
            self.instructions.sending = None;
            self.memory.sending = None;
            self.instructions.confirmed = 0;
            self.memory.confirmed = 0;
        }
    }

    #[cfg(feature = "host")]
    fn pending(&mut self, edit: &WorkspaceEdit) -> &mut PendingSave {
        match edit {
            WorkspaceEdit::Instructions(_) => &mut self.instructions,
            WorkspaceEdit::Memory(_) => &mut self.memory,
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save(
        &mut self,
        edit: WorkspaceEdit,
        from_settings: bool,
    ) -> std::io::Result<Option<WorkspaceWrite>> {
        let replacing = self.replacing;
        let pending = self.pending(&edit);
        pending.stage(edit, from_settings)?;
        Ok(if replacing { None } else { pending.next() })
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(
        &mut self,
        edit: WorkspaceEdit,
        result: Result<WorkspaceResult, Failure>,
    ) -> Option<WorkspaceWrite> {
        self.pending(&edit).saved(edit, result)
    }

    #[cfg(feature = "host")]
    pub(super) fn workspace_saves(&mut self) -> [Option<WorkspaceWrite>; 2] {
        if self.replacing {
            return [None, None];
        }
        [self.instructions.next(), self.memory.next()]
    }

    #[cfg(feature = "host")]
    pub(super) fn problem(&self, file: DosiFile) -> Option<crate::text::Text> {
        let pending = match file {
            DosiFile::Instructions => &self.instructions,
            DosiFile::Memory => &self.memory,
        };
        match pending.problem.as_ref()? {
            SaveProblem::Conflict => Some(text!(
                "This file changed on another computer. Your copy is saved here. Save again to use it everywhere."
            )),
            SaveProblem::Rejected(message) => Some(message.clone()),
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn workspace(&mut self, log: &mut super::DosiLog) -> (bool, bool) {
        let instructions =
            self.replacing && log.instructions.is_none() && self.instructions.latest.is_none();
        let memory = self.replacing && log.memory.is_none() && self.memory.latest.is_none();
        log.instructions = self
            .instructions
            .receive(log.instructions.take(), log.sequence);
        log.memory = self.memory.receive(log.memory.take(), log.sequence);
        (instructions, memory)
    }

    pub(super) fn retry(&mut self) -> Again {
        let write = self.outbox.next();
        let wanted =
            self.reading == Reading::Wanted || (self.reading == Reading::Idle && self.needs_sync());
        let sync = wanted.then(|| self.sync()).flatten();
        Again {
            write,
            sync,
            #[cfg(feature = "host")]
            saves: self.workspace_saves(),
        }
    }

    pub(super) fn backoff(&mut self) -> Duration {
        self.backoff.wait()
    }

    pub(super) const fn hurry(&mut self) {
        self.backoff.worked();
    }
}

fn shorten(text: &mut String, limit: usize) {
    if text.len() > limit {
        *text = clip(text, limit);
    }
}

fn fit(mut record: DosiRecord) -> DosiRecord {
    let item = match &mut record {
        DosiRecord::Ask { context, item, .. } => {
            if let Some(context) = context {
                shorten(context, TOOL_BYTES);
            }
            item
        }
        DosiRecord::Item { item, .. } => item,
        _ => return record,
    };
    match &mut item.body {
        DosiBody::Person { text, .. } => shorten(text, MAX_MESSAGE_BYTES),
        DosiBody::Text { text, .. } => shorten(text, MAX_TEXT_BYTES),
        DosiBody::Reasoning { text, .. } => shorten(text, REASONING_BYTES),
        DosiBody::Tool { text, output, .. } => {
            for value in [text, output].into_iter().flatten() {
                shorten(value, TOOL_BYTES);
            }
        }
        _ => {}
    }
    record
}

impl DosiRecord {
    pub(super) fn extra_reply_bytes(&self) -> usize {
        if let Self::Item { item, .. } = self
            && let DosiBody::Text { text, .. } = &item.body
        {
            text.len().saturating_sub(MAX_MESSAGE_BYTES)
        } else {
            0
        }
    }

    pub(crate) fn shorten_reply(&mut self) -> bool {
        let Self::Item { item, .. } = self else {
            return false;
        };
        let DosiBody::Text { text, .. } = &mut item.body else {
            return false;
        };
        let before = text.len();
        shorten(text, MAX_MESSAGE_BYTES);
        text.len() < before
    }
}
