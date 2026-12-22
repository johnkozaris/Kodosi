//! The two Dosi workspace files share one path for disk edits, settings and remote updates.
use super::{DosiFile, Engine, Output, WorkspaceEdit, folder};
use crate::{
    Error, Result,
    dosi::{
        DosiInstructions, MAX_INSTRUCTIONS_BYTES, MAX_MEMORY_BYTES, MAX_MEMORY_LINES, check_memory,
        memory_lines,
    },
};
use std::path::Path;

impl DosiFile {
    fn normalized(self, text: Option<&str>) -> WorkspaceEdit {
        let text = text
            .map(str::trim)
            .filter(|text| match self {
                Self::Instructions => !text.is_empty() && *text != folder::DEFAULT_SOUL.trim(),
                Self::Memory => folder::has_memory_content(text),
            })
            .map(str::to_owned);
        match self {
            Self::Instructions => WorkspaceEdit::Instructions(text),
            Self::Memory => WorkspaceEdit::Memory(text),
        }
    }
}

impl Engine {
    fn stored(&self, file: DosiFile) -> Option<String> {
        match file {
            DosiFile::Instructions => self.chat.store.instructions(),
            DosiFile::Memory => self.chat.store.memory(self.chat.book()),
        }
    }

    fn store_edit(&mut self, edit: &WorkspaceEdit) -> std::io::Result<()> {
        match edit {
            WorkspaceEdit::Instructions(text) => {
                self.chat.store.set_instructions(text.as_deref())?;
                self.edited = text.is_some();
            }
            WorkspaceEdit::Memory(text) => {
                self.chat
                    .store
                    .set_memory(self.chat.book(), text.as_deref())?;
                self.memory_edited = text.is_some();
            }
        }
        Ok(())
    }

    fn displayed(&self, file: DosiFile) -> DosiInstructions {
        match file {
            DosiFile::Instructions => DosiInstructions::new(self.instructions(), self.edited),
            DosiFile::Memory => DosiInstructions::new(self.memory_text(), self.memory_edited),
        }
    }

    pub(crate) fn read_file(&mut self, file: DosiFile, out: &mut Output) -> DosiInstructions {
        self.sync_local_files(out);
        self.displayed(file)
    }

    pub(crate) fn write_file(
        &mut self,
        file: DosiFile,
        revision: &str,
        text: Option<&str>,
        out: &mut Output,
    ) -> Result<DosiInstructions> {
        if let (DosiFile::Memory, Some(text)) = (file, text) {
            check_memory(text)?;
        }
        if self.read_file(file, out).revision != revision || !self.can_mirror(file) {
            return Err(Error::Refused(text!(
                "This file changed. Reload it before saving."
            )));
        }
        let edit = file.normalized(text);
        self.adopt(&edit, true, out)?;
        self.chat.save(edit, true, out)?;
        Ok(self.displayed(file))
    }

    pub(super) fn adopt(
        &mut self,
        edit: &WorkspaceEdit,
        replace: bool,
        out: &mut Output,
    ) -> Result<()> {
        let file = edit.file();
        if self.stored(file).as_deref() == edit.text() {
            return Ok(());
        }
        self.store_edit(edit)?;
        self.prepare_folder(replace.then_some(file))?;
        self.restart_process();
        out.snapshot = true;
        Ok(())
    }

    pub(super) fn prepare_folder(&mut self, replace: Option<DosiFile>) -> std::io::Result<()> {
        let mirror = |file| replace == Some(file) || self.can_mirror(file);
        let soul = mirror(DosiFile::Instructions).then(|| mirrored_text(&self.instructions()));
        let memory = mirror(DosiFile::Memory).then(|| mirrored_text(&self.memory_text()));
        let write_soul = soul.as_deref();
        let write_memory = memory.as_deref();
        folder::prepare(&self.folder, write_soul, write_memory)?;
        self.skills_text = Some(folder::skills(&self.folder));
        let mut changed = false;
        if let Some(soul) = write_soul {
            let soul_hash = crate::hex::sha256_hex(soul.as_bytes());
            if self.saved.mirrored_soul.as_deref() != Some(soul_hash.as_str()) {
                self.saved.mirrored_soul = Some(soul_hash);
                changed = true;
            }
        }
        if let Some(memory) = write_memory {
            let user = self.chat.book_user();
            let memory_hash = crate::hex::sha256_hex(memory.as_bytes());
            if self.saved.mirrored_memory_user != user
                || self.saved.mirrored_memory.as_deref() != Some(memory_hash.as_str())
            {
                self.saved.mirrored_memory = Some(memory_hash);
                self.saved.mirrored_memory_user = user;
                changed = true;
            }
        }
        if changed {
            self.save();
        }
        Ok(())
    }

    pub(super) fn instructions(&self) -> String {
        self.chat
            .store
            .instructions()
            .unwrap_or_else(|| folder::DEFAULT_SOUL.to_owned())
    }

    pub(super) fn memory_text(&self) -> String {
        self.chat
            .store
            .memory(self.chat.book())
            .unwrap_or_else(|| folder::DEFAULT_MEMORY.to_owned())
    }

    fn disk_edit(&self, file: DosiFile) -> Option<LocalFileEdit> {
        let (hash, limit, lines) = match file {
            DosiFile::Instructions => (
                self.saved.mirrored_soul.as_deref(),
                MAX_INSTRUCTIONS_BYTES,
                None,
            ),
            DosiFile::Memory if self.saved.mirrored_memory_user != self.chat.book_user() => {
                return matches!(self.folder.join(file.name()).try_exists(), Ok(false))
                    .then_some(LocalFileEdit::Unchanged);
            }
            DosiFile::Memory => (
                self.saved.mirrored_memory.as_deref(),
                MAX_MEMORY_BYTES,
                Some(MAX_MEMORY_LINES),
            ),
        };
        Some(read_edited_file(
            &self.folder.join(file.name()),
            hash,
            hash.is_none() && self.stored(file).is_none(),
            limit,
            lines,
        ))
    }

    fn can_mirror(&self, file: DosiFile) -> bool {
        matches!(self.disk_edit(file), Some(LocalFileEdit::Unchanged))
    }

    pub(super) fn sync_local_files(&mut self, out: &mut Output) {
        self.sync_files(false, out);
    }

    pub(super) fn sync_files(&mut self, after_turn: bool, out: &mut Output) {
        for file in [DosiFile::Instructions, DosiFile::Memory] {
            let Some(edit) = self.disk_edit(file) else {
                continue;
            };
            let (text, hash) = match edit {
                LocalFileEdit::Changed(text, hash) => (text, hash),
                LocalFileEdit::Unchanged => {
                    *self.unusable(file) = false;
                    continue;
                }
                LocalFileEdit::TooLarge | LocalFileEdit::Invalid => {
                    self.note_unusable_local_file(file, matches!(edit, LocalFileEdit::TooLarge));
                    continue;
                }
            };
            *self.unusable(file) = false;
            let edit = file.normalized(Some(&text));
            if self.stored(file).as_deref() != edit.text() {
                if let Err(error) = self
                    .chat
                    .save(edit.clone(), false, out)
                    .and_then(|()| self.store_edit(&edit))
                {
                    tracing::warn!(%error, file = file.name(), "Dosi could not save a local edit");
                    continue;
                }
                if file == DosiFile::Instructions || !after_turn || !self.turn_ran_tool {
                    self.restart_process();
                }
                out.snapshot = true;
            }
            match file {
                DosiFile::Instructions => self.saved.mirrored_soul = Some(hash),
                DosiFile::Memory => self.saved.mirrored_memory = Some(hash),
            }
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

    fn unusable(&mut self, file: DosiFile) -> &mut bool {
        match file {
            DosiFile::Instructions => &mut self.oversized_soul,
            DosiFile::Memory => &mut self.oversized_memory,
        }
    }

    fn note_unusable_local_file(&mut self, file: DosiFile, too_large: bool) {
        let is_memory = file == DosiFile::Memory;
        let flag = self.unusable(file);
        let file = file.name();
        let kib = if is_memory {
            MAX_MEMORY_BYTES / 1024
        } else {
            MAX_INSTRUCTIONS_BYTES / 1024
        };
        if too_large {
            tracing::warn!(
                file,
                kib,
                "local profile file exceeds sync limit and was not synced"
            );
        } else {
            tracing::warn!(
                file,
                "local profile file is not valid UTF-8 text and was not synced"
            );
        }
        if !*flag {
            *flag = true;
            let notice = match (too_large, is_memory) {
                (true, true) => format!(
                    "(Kodosi note: `{file}` exceeds the {MAX_MEMORY_LINES}-line / {kib} KiB limit, so your local edit was kept on disk but not synced or loaded into your instructions. Trim `{file}`—move longer notes into `notes/` with one-line pointers—to sync it.)"
                ),
                (true, false) => format!(
                    "(Kodosi note: `{file}` exceeds the {kib} KiB sync limit, so your local edit was kept on disk but not synced or loaded into your instructions. Trim `{file}` below {kib} KiB to sync it.)"
                ),
                (false, _) => format!(
                    "(Kodosi note: `{file}` is not valid UTF-8 text, so your local edit was kept on disk but not synced or loaded into your instructions.)"
                ),
            };
            self.notes.push(notice);
        }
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
    max_bytes: usize,
    max_lines: Option<usize>,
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
    if max_lines.is_some_and(|max| memory_lines(&text) > max) {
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
