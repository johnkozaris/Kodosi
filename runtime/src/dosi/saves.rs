//! Edits of Dosi's two files on their way to the person's other computers.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{
    DosiFile, Failure, MAX_INSTRUCTIONS_BYTES, SharedText,
    store::{Book, SHARED, Store},
};
use crate::text::Text;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkspaceEdit {
    pub file: DosiFile,
    pub text: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct WorkspaceWrite {
    pub edit: WorkspaceEdit,
    pub base: String,
    pub previous: Option<String>,
}

pub(crate) enum WorkspaceResult {
    Confirmed(u64),
    Changed(String),
}

impl WorkspaceWrite {
    pub(super) fn fingerprint(text: Option<&str>) -> String {
        crate::hex::sha256_hex(text.unwrap_or_default().as_bytes())
    }

    pub(crate) fn check(&self, text: Option<&str>, sequence: u64) -> Option<WorkspaceResult> {
        if self.edit.text.as_deref() == text {
            return Some(WorkspaceResult::Confirmed(sequence));
        }
        let current = Self::fingerprint(text);
        (current != self.base && self.previous.as_ref() != Some(&current))
            .then_some(WorkspaceResult::Changed(current))
    }

    fn persist(&self, path: &Path) -> std::io::Result<()> {
        kodosi_os::fs::write_private_queue(path, &serde_json::to_vec(self)?)
    }
}

enum SaveProblem {
    Conflict,
    Rejected(Text),
}

pub(super) struct PendingSave {
    path: PathBuf,
    base: String,
    sending: Option<String>,
    latest: Option<WorkspaceWrite>,
    confirmed: u64,
    problem: Option<SaveProblem>,
}

impl PendingSave {
    pub(super) fn open(store: &Store, user: Uuid, file: DosiFile) -> Self {
        let path = store.pending_file(user, file);
        let latest = crate::runtime::saver::read_json::<WorkspaceWrite>(
            &path,
            6 * MAX_INSTRUCTIONS_BYTES + 1024,
        )
        .ok()
        .filter(|write| write.edit.file == file);
        Self {
            path,
            base: WorkspaceWrite::fingerprint(store.text(Book::Shared(user), file).as_deref()),
            sending: None,
            latest,
            confirmed: 0,
            problem: None,
        }
    }

    pub(super) fn stage(
        &mut self,
        edit: WorkspaceEdit,
        from_settings: bool,
    ) -> std::io::Result<()> {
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
                        .unwrap_or_else(|| WorkspaceWrite::fingerprint(p.edit.text.as_deref()))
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

    pub(super) fn next(&mut self) -> Option<WorkspaceWrite> {
        if self.sending.is_some() || self.problem.is_some() {
            return None;
        }
        let write = self.latest.as_ref()?;
        self.sending = Some(WorkspaceWrite::fingerprint(write.edit.text.as_deref()));
        Some(write.clone())
    }

    pub(super) fn saved(
        &mut self,
        edit: &WorkspaceEdit,
        result: Result<WorkspaceResult, Failure>,
    ) -> Option<WorkspaceWrite> {
        self.sending = None;
        match result {
            Ok(WorkspaceResult::Confirmed(sequence)) => {
                self.confirmed = sequence;
                self.base = WorkspaceWrite::fingerprint(edit.text.as_deref());
                if let Some(write) = &mut self.latest
                    && write.edit != *edit
                {
                    write.base.clone_from(&self.base);
                    write.previous = None;
                    // The next write may arrive even if we never see its reply.
                    if let Err(error) = write.persist(&self.path) {
                        tracing::warn!(%error, "Dosi's pending workspace edit could not be updated");
                        self.problem = Some(SaveProblem::Rejected(text!(
                            "{name} could not be saved.",
                            name = edit.file.name()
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
                if self
                    .latest
                    .as_ref()
                    .is_some_and(|write| write.edit != *edit)
                {
                    return self.next();
                }
                self.problem = Some(SaveProblem::Rejected(failure.message));
            }
            Err(_) => {}
        }
        None
    }

    /// The text of another computer, unless an edit of this one is still on its way.
    pub(super) fn receive(&mut self, text: SharedText, sequence: u64) -> Option<SharedText> {
        if self.waits() || sequence < self.confirmed {
            return None;
        }
        self.base = WorkspaceWrite::fingerprint(text.text.as_deref());
        Some(text)
    }

    pub(super) const fn waits(&self) -> bool {
        self.latest.is_some()
    }

    pub(super) fn problem(&self) -> Option<Text> {
        Some(match self.problem.as_ref()? {
            SaveProblem::Conflict => text!(
                "This file changed on another computer. Your copy is saved here. Save again to use it everywhere."
            ),
            SaveProblem::Rejected(message) => message.clone(),
        })
    }

    pub(super) fn reset(&mut self) {
        self.sending = None;
        self.confirmed = 0;
    }
}

impl Store {
    pub(super) fn text_path(&self, book: Book, file: DosiFile) -> PathBuf {
        let name = file.name().to_ascii_lowercase();
        match book {
            Book::Local => self.root.join(name),
            Book::Shared(user) => self.root.join(SHARED).join(format!("{user}.{name}")),
        }
    }

    pub(super) fn pending_file(&self, user: Uuid, file: DosiFile) -> PathBuf {
        self.text_path(Book::Shared(user), file)
            .with_added_extension("pending")
    }

    pub(super) fn text(&self, book: Book, file: DosiFile) -> Option<String> {
        std::fs::read_to_string(self.text_path(book, file))
            .ok()
            .filter(|text| !text.trim().is_empty())
    }

    pub(super) fn set_text(&self, book: Book, edit: &WorkspaceEdit) -> std::io::Result<()> {
        let path = self.text_path(book, edit.file);
        if let Some(text) = &edit.text {
            return kodosi_os::fs::write_private(&path, text.as_bytes());
        }
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
