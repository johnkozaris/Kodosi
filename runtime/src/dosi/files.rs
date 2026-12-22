//! The two files of Dosi: who it is, and what it remembers. The person's computers share both.

use std::ops::{Index, IndexMut};

use serde::{Deserialize, Serialize};

pub const MAX_INSTRUCTIONS_BYTES: usize = 32 * 1024;
pub const MAX_MEMORY_BYTES: usize = 12 * 1024;
pub const MAX_MEMORY_LINES: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiFile {
    Instructions,
    Memory,
}

impl DosiFile {
    pub(crate) const ALL: [Self; 2] = [Self::Instructions, Self::Memory];
}

/// One value for each file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PerFile<T> {
    pub instructions: T,
    pub memory: T,
}

#[cfg(feature = "host")]
impl<T> PerFile<T> {
    pub(crate) fn of(mut value: impl FnMut(DosiFile) -> T) -> Self {
        Self {
            instructions: value(DosiFile::Instructions),
            memory: value(DosiFile::Memory),
        }
    }
}

impl<T> Index<DosiFile> for PerFile<T> {
    type Output = T;

    fn index(&self, file: DosiFile) -> &T {
        match file {
            DosiFile::Instructions => &self.instructions,
            DosiFile::Memory => &self.memory,
        }
    }
}

impl<T> IndexMut<DosiFile> for PerFile<T> {
    fn index_mut(&mut self, file: DosiFile) -> &mut T {
        match file {
            DosiFile::Instructions => &mut self.instructions,
            DosiFile::Memory => &mut self.memory,
        }
    }
}

/// A file as Settings shows it. `edited` means that these are not the words Dosi comes with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiFileText {
    pub revision: String,
    pub text: String,
    pub edited: bool,
}

/// What another computer saved. No text means the words that Dosi comes with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedText {
    pub text: Option<String>,
}

pub(super) fn memory_lines(text: &str) -> usize {
    text.trim_end_matches(['\r', '\n']).lines().count()
}

#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryUsage {
    pub lines: usize,
    pub valid: bool,
}

pub fn memory_usage(text: &str) -> MemoryUsage {
    let lines = memory_lines(text);
    let fits = text.len() <= MAX_MEMORY_BYTES && lines <= MAX_MEMORY_LINES;
    MemoryUsage {
        lines,
        valid: !text.contains('\0') && (fits || text.trim().is_empty()),
    }
}

pub(crate) fn check_memory(text: &str) -> crate::Result<()> {
    if memory_usage(text).valid {
        return Ok(());
    }
    if text.contains('\0') {
        return Err(crate::Error::Invalid(
            "memory must not contain NUL bytes".to_owned(),
        ));
    }
    Err(crate::Error::Refused(text!(
        "Dosi's memory has at most {lines} lines and {kib} KB.",
        lines = MAX_MEMORY_LINES,
        kib = MAX_MEMORY_BYTES / 1024,
    )))
}
