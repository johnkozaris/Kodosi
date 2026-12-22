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
    DosiFile, Failure, PerFile, WorkspaceEdit, WorkspaceResult, WorkspaceWrite, saves::PendingSave,
};
use crate::network::Backoff;

const REASONING_BYTES: usize = 8 * 1024;
const TOOL_BYTES: usize = 4 * 1024;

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
    pub saves: Vec<WorkspaceWrite>,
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
    saves: PerFile<PendingSave>,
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
            saves: PerFile::of(|file| PendingSave::open(store, user, file)),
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
        for file in DosiFile::ALL {
            self.saves[file].reset();
        }
    }

    #[cfg(feature = "host")]
    pub(super) fn save(
        &mut self,
        edit: WorkspaceEdit,
        from_settings: bool,
    ) -> std::io::Result<Option<WorkspaceWrite>> {
        let save = &mut self.saves[edit.file];
        save.stage(edit, from_settings)?;
        Ok(if self.replacing { None } else { save.next() })
    }

    #[cfg(feature = "host")]
    pub(super) fn saved(
        &mut self,
        edit: &WorkspaceEdit,
        result: Result<WorkspaceResult, Failure>,
    ) -> Option<WorkspaceWrite> {
        self.saves[edit.file].saved(edit, result)
    }

    #[cfg(feature = "host")]
    pub(super) fn workspace_saves(&mut self) -> Vec<WorkspaceWrite> {
        if self.replacing {
            return Vec::new();
        }
        DosiFile::ALL
            .into_iter()
            .filter_map(|file| self.saves[file].next())
            .collect()
    }

    #[cfg(feature = "host")]
    pub(super) fn problem(&self, file: DosiFile) -> Option<crate::text::Text> {
        self.saves[file].problem()
    }

    /// Leaves in the log what this computer takes over, and names the files that the server
    /// does not have although it was read from its start.
    #[cfg(feature = "host")]
    pub(super) fn workspace(&mut self, log: &mut super::DosiLog) -> Vec<DosiFile> {
        let mut missing = Vec::new();
        for file in DosiFile::ALL {
            let save = &mut self.saves[file];
            match log.files[file].take() {
                Some(text) => log.files[file] = save.receive(text, log.sequence),
                None if self.synced.is_none() && !save.waits() => missing.push(file),
                None => {}
            }
        }
        missing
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
