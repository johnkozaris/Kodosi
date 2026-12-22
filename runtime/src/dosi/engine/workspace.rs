//! Both files share one path for edits on disk, in Settings and on other computers.
use super::{DosiFile, Engine, Output, PerFile, WorkspaceEdit, folder};
use crate::{
    Error, Result,
    dosi::{
        DosiFileText, MAX_INSTRUCTIONS_BYTES, MAX_MEMORY_BYTES, MAX_MEMORY_LINES, WorkspaceWrite,
        check_memory, files::memory_lines, store::Book,
    },
    text::Text,
};
use std::path::Path;

#[derive(Default)]
pub(super) struct FileState {
    /// The person's words, not the ones that Dosi comes with.
    pub edited: bool,
    /// The copy in the folder cannot be used. Dosi was told.
    pub unusable: bool,
}

impl DosiFile {
    fn edit(self, text: Option<&str>) -> WorkspaceEdit {
        let text = text
            .map(str::trim)
            .filter(|text| match self {
                Self::Instructions => !text.is_empty() && *text != folder::DEFAULT_SOUL.trim(),
                Self::Memory => folder::has_memory_content(text),
            })
            .map(str::to_owned);
        WorkspaceEdit { file: self, text }
    }
}

impl Engine {
    fn stored(&self, file: DosiFile) -> Option<String> {
        self.chat.store.text(self.chat.book(), file)
    }

    pub(super) fn text(&self, file: DosiFile) -> String {
        self.stored(file)
            .unwrap_or_else(|| file.original().to_owned())
    }

    fn store_edit(&mut self, edit: &WorkspaceEdit) -> std::io::Result<()> {
        self.chat.store.set_text(self.chat.book(), edit)?;
        self.files[edit.file].edited = edit.text.is_some();
        Ok(())
    }

    /// Opens the files of the account that Dosi now works for. The first one to sign in takes
    /// along what was written here before.
    pub(super) fn open_files(&mut self, joining: bool) {
        for file in DosiFile::ALL {
            let text = self.stored(file);
            self.files[file] = FileState {
                edited: text.is_some(),
                unusable: false,
            };
            if joining
                && text.is_none()
                && let text @ Some(_) = self.chat.store.text(Book::Local, file)
                && let Err(error) = self.store_edit(&WorkspaceEdit { file, text })
            {
                tracing::warn!(%error, file = file.name(), "Dosi's file did not go with the account");
            }
        }
    }

    /// The server was read from its start and has no such file.
    pub(super) fn offer(&mut self, file: DosiFile, out: &mut Output) {
        let text = self.stored(file);
        if text.is_none() {
            return;
        }
        let taken = text == self.chat.store.text(Book::Local, file);
        if let Err(error) = self.chat.save(WorkspaceEdit { file, text }, false, out) {
            tracing::warn!(%error, file = file.name(), "Dosi's file was not queued");
        } else if taken {
            // It is this account's now. The next one to sign in here must not get it.
            let none = WorkspaceEdit { file, text: None };
            drop(self.chat.store.set_text(Book::Local, &none));
        }
    }

    fn displayed(&self, file: DosiFile) -> DosiFileText {
        let text = self.text(file);
        DosiFileText {
            revision: WorkspaceWrite::fingerprint(Some(&text)),
            text,
            edited: self.files[file].edited,
        }
    }

    pub(super) fn file_problem(&self, file: DosiFile) -> Option<Text> {
        if self.files[file].unusable {
            return Some(text!(
                "{name} on this computer is too long or damaged, so Dosi does not use it. Save here to replace it.",
                name = file.name()
            ));
        }
        self.chat.workspace_problem(file)
    }

    pub(crate) fn read_file(&mut self, file: DosiFile, out: &mut Output) -> DosiFileText {
        self.sync_local_files(out);
        self.displayed(file)
    }

    pub(crate) fn write_file(
        &mut self,
        file: DosiFile,
        revision: &str,
        text: Option<&str>,
        out: &mut Output,
    ) -> Result<DosiFileText> {
        if let (DosiFile::Memory, Some(text)) = (file, text) {
            check_memory(text)?;
        }
        if self.read_file(file, out).revision != revision {
            return Err(Error::Refused(text!(
                "This file changed. Reload it before saving."
            )));
        }
        let edit = file.edit(text);
        self.adopt(&edit, &[file], out)?;
        self.chat.save(edit, true, out)?;
        Ok(self.displayed(file))
    }

    /// Takes over a text, and writes it into the folder. An unread edit there stays,
    /// unless the file is one to `replace`.
    pub(super) fn adopt(
        &mut self,
        edit: &WorkspaceEdit,
        replace: &[DosiFile],
        out: &mut Output,
    ) -> Result<()> {
        if self.stored(edit.file) != edit.text {
            self.store_edit(edit)?;
            self.restart_process();
            out.snapshot = true;
        } else if replace.is_empty() {
            return Ok(());
        }
        self.prepare_folder(replace)?;
        for file in replace {
            out.snapshot |= std::mem::take(&mut self.files[*file].unusable);
        }
        Ok(())
    }

    pub(super) fn prepare_folder(&mut self, replace: &[DosiFile]) -> std::io::Result<()> {
        let texts = PerFile::of(|file| {
            (replace.contains(&file) || self.can_mirror(file))
                .then(|| mirrored_text(&self.text(file)))
        });
        folder::prepare(&self.folder, &texts)?;
        self.skills_text = Some(folder::skills(&self.folder));
        let user = self.chat.book_user();
        let mut changed = false;
        for file in DosiFile::ALL {
            let Some(text) = &texts[file] else {
                continue;
            };
            let hash = Some(crate::hex::sha256_hex(text.as_bytes()));
            changed |= self.saved.mirrored_user != user || *self.saved.mirrored(file) != hash;
            self.saved.mirrored_user = user;
            *self.saved.mirrored(file) = hash;
        }
        if changed {
            self.save();
        }
        Ok(())
    }

    fn disk_edit(&mut self, file: DosiFile) -> Option<LocalFileEdit> {
        let path = self.folder.join(file.name());
        if self.saved.mirrored_user != self.chat.book_user() {
            return matches!(path.try_exists(), Ok(false)).then_some(LocalFileEdit::Unchanged);
        }
        let hash = self.saved.mirrored(file).clone();
        Some(read_edited_file(
            &path,
            hash.as_deref(),
            hash.is_none() && self.stored(file).is_none(),
            match file {
                DosiFile::Instructions => (MAX_INSTRUCTIONS_BYTES, usize::MAX),
                DosiFile::Memory => (MAX_MEMORY_BYTES, MAX_MEMORY_LINES),
            },
        ))
    }

    fn can_mirror(&mut self, file: DosiFile) -> bool {
        matches!(self.disk_edit(file), Some(LocalFileEdit::Unchanged))
    }

    pub(super) fn sync_local_files(&mut self, out: &mut Output) {
        self.sync_files(false, out);
    }

    pub(super) fn sync_files(&mut self, after_turn: bool, out: &mut Output) {
        for file in DosiFile::ALL {
            let Some(edit) = self.disk_edit(file) else {
                continue;
            };
            let (text, hash) = match edit {
                LocalFileEdit::TooLarge | LocalFileEdit::Invalid => {
                    self.note_unusable(file, matches!(edit, LocalFileEdit::TooLarge), out);
                    continue;
                }
                LocalFileEdit::Unchanged | LocalFileEdit::Changed(..) => {
                    out.snapshot |= std::mem::take(&mut self.files[file].unusable);
                    let LocalFileEdit::Changed(text, hash) = edit else {
                        continue;
                    };
                    (text, hash)
                }
            };
            let edit = file.edit(Some(&text));
            if self.stored(file) != edit.text {
                if let Err(error) = self
                    .chat
                    .save(edit.clone(), false, out)
                    .and_then(|()| self.store_edit(&edit))
                {
                    tracing::warn!(%error, file = file.name(), "Dosi could not save a local edit");
                    continue;
                }
                if file == DosiFile::Instructions || !after_turn || !self.doing.ran_tool {
                    self.restart_process();
                }
                out.snapshot = true;
            }
            *self.saved.mirrored(file) = Some(hash);
            self.save();
        }
        if let Some(known) = &self.skills_text {
            let skills = folder::skills(&self.folder);
            if skills != *known {
                self.skills_text = Some(skills);
                self.restart_process();
            }
        }
    }

    fn note_unusable(&mut self, file: DosiFile, too_large: bool, out: &mut Output) {
        if std::mem::replace(&mut self.files[file].unusable, true) {
            return;
        }
        out.snapshot = true;
        let name = file.name();
        tracing::warn!(
            file = name,
            too_large,
            "Dosi's file in the folder cannot be used"
        );
        let (problem, cure) = match file {
            _ if !too_large => ("is not valid UTF-8 text".to_owned(), String::new()),
            DosiFile::Instructions => {
                let kib = MAX_INSTRUCTIONS_BYTES / 1024;
                (
                    format!("exceeds the {kib} KiB sync limit"),
                    format!(" Trim `{name}` below {kib} KiB to sync it."),
                )
            }
            DosiFile::Memory => (
                format!(
                    "exceeds the {MAX_MEMORY_LINES}-line / {} KiB limit",
                    MAX_MEMORY_BYTES / 1024
                ),
                format!(
                    " Trim `{name}`—move longer notes into `notes/` with one-line pointers—to sync it."
                ),
            ),
        };
        self.doing.notes.push(format!(
            "(Kodosi note: `{name}` {problem}, so your local edit was kept on disk but not synced or loaded into your instructions.{cure})"
        ));
    }
}

fn mirrored_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

enum LocalFileEdit {
    Unchanged,
    Changed(String, String),
    TooLarge,
    Invalid,
}

fn read_edited_file(
    path: &Path,
    mirrored_hash: Option<&str>,
    adopt_without_mirror: bool,
    (max_bytes, max_lines): (usize, usize),
) -> LocalFileEdit {
    use std::io::Read as _;

    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return LocalFileEdit::Unchanged;
        }
        Err(_) => return LocalFileEdit::Invalid,
    };
    let mut bytes = Vec::new();
    let most = u64::try_from(max_bytes + 1).unwrap_or(u64::MAX);
    if file.take(most).read_to_end(&mut bytes).is_err() {
        return LocalFileEdit::Invalid;
    }
    if bytes.len() > max_bytes {
        return LocalFileEdit::TooLarge;
    }
    let Ok(text) = String::from_utf8(bytes) else {
        return LocalFileEdit::Invalid;
    };
    if memory_lines(&text) > max_lines {
        return LocalFileEdit::TooLarge;
    }
    if text.contains('\0') {
        return LocalFileEdit::Invalid;
    }
    let hash = crate::hex::sha256_hex(text.as_bytes());
    if mirrored_hash == Some(hash.as_str()) {
        return LocalFileEdit::Unchanged;
    }
    if mirrored_hash.is_none() && !adopt_without_mirror {
        return LocalFileEdit::Unchanged;
    }
    LocalFileEdit::Changed(text, hash)
}
