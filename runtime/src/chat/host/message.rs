//! A message of a person as the agent gets it: its files are on this computer, and a long text is
//! one of them.

use std::path::{Path, PathBuf};

use super::agent::is_command;
use crate::{
    chat::MOST_MESSAGE,
    terminal::{Attached, MOST_MESSAGE_FILES, SentFile, keep_file},
    text::Text,
};

const INLINE_BYTES: usize = 8 * 1024;
const INLINE_LINES: usize = 120;
const HEAD_BYTES: usize = 700;
const HEAD_LINES: usize = 8;
const TAIL_BYTES: usize = 350;
const TAIL_LINES: usize = 5;

pub(super) fn has_files(attached: &Attached) -> bool {
    !attached.pictures.is_empty() || !attached.files.is_empty()
}

#[derive(Default)]
pub(super) struct Kept {
    pub(super) text: String,
    pub(super) pictures: Vec<String>,
    pub(super) files: Vec<String>,
    pub(super) sizes: Vec<(String, (u32, u32))>,
}

impl Kept {
    /// Refuses what does not fit before it keeps anything.
    pub(super) async fn new(
        folder: Option<PathBuf>,
        text: &str,
        attached: Attached,
    ) -> Result<Self, Text> {
        let text = text.trim();
        let long = text.len() > INLINE_BYTES || text.matches('\n').count() >= INLINE_LINES;
        let becomes_file = long
            && folder.is_some()
            && attached.files.len() < MOST_MESSAGE_FILES
            && !is_command(text);
        if text.len() > MOST_MESSAGE && !becomes_file {
            return Err(text!("The text is empty or too long."));
        }
        let mut kept = Self {
            text: text.to_owned(),
            ..Self::default()
        };
        if !has_files(&attached) && !becomes_file {
            return Ok(kept);
        }
        let unkept = || text!("Kodosi could not keep the files of this message. Send it again.");
        let folder = folder.ok_or_else(unkept)?;
        let keeping = tokio::task::spawn_blocking(move || {
            for picture in attached.pictures {
                kept.sizes.push((picture.name(), picture.size()));
                kept.pictures.push(keep(&folder, &picture.into_file())?);
            }
            for file in &attached.files {
                kept.files.push(keep(&folder, file)?);
            }
            if becomes_file {
                let whole = SentFile::new(kept.text.clone().into(), "message.txt".to_owned());
                if let Some(path) = whole.ok().and_then(|file| keep(&folder, &file)) {
                    kept.files.push(path);
                    kept.text = ends_of(&kept.text);
                } else if kept.text.len() > MOST_MESSAGE {
                    return None;
                }
            }
            Some(kept)
        });
        keeping.await.ok().flatten().ok_or_else(unkept)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.text.is_empty() && self.pictures.is_empty() && self.files.is_empty()
    }
}

fn keep(folder: &Path, file: &SentFile) -> Option<String> {
    match keep_file(folder, file).map(|path| path.into_os_string().into_string()) {
        Ok(Ok(path)) => Some(path),
        Ok(Err(_)) => {
            tracing::warn!("a file of a message has a path that is not UTF-8");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "a file of a message was not kept");
            None
        }
    }
}

/// The first and the last lines of a long text.
fn ends_of(text: &str) -> String {
    let head = &text[..text.floor_char_boundary(HEAD_BYTES)];
    let head = head
        .match_indices('\n')
        .nth(HEAD_LINES - 1)
        .map_or(head, |(end, _)| &head[..end]);
    let tail = &text[text.ceil_char_boundary(text.len().saturating_sub(TAIL_BYTES))..];
    let tail = tail
        .rmatch_indices('\n')
        .nth(TAIL_LINES - 1)
        .map_or(tail, |(at, _)| &tail[at..]);
    format!("{}\n…\n{}", head.trim_end(), tail.trim_start())
}
