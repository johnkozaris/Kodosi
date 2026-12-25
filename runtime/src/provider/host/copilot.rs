//! What the Copilot CLI writes down: a folder for each conversation, and an index of all of them.

mod index;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use super::storage;

pub(super) use index::list;

const EVENTS: &str = "events.jsonl";
const MAX_HEAD_BYTES: u64 = 64 * 1024;

fn conversations(state_root: &Path) -> PathBuf {
    state_root.join("session-state")
}

pub(super) fn file(state_root: &Path, directory: &Path, id: &str) -> Result<File, String> {
    let conversation = storage::open_directory(&conversations(state_root), id)?;
    let stored = index::directory(state_root, id)?;
    if storage::canonical_directory(&stored)? != directory {
        return Err("Copilot conversation does not belong to this working directory".to_owned());
    }
    storage::open_file(&conversation, EVENTS)
}

/// Refuses a conversation that is open, or that works in another folder.
pub(super) fn closed(
    state_root: &Path,
    directory: &Path,
    id: &str,
    file: File,
) -> Result<(), String> {
    let root = conversations(state_root);
    works_in(directory, file, &storage::open_directory(&root, id)?)?;
    let mut locks = locks(&root.join(id));
    if locks.any(|(pid, _)| kodosi_os::process::is_running(pid)) {
        return Err("Copilot conversation may still be open; close it before resuming".to_owned());
    }
    Ok(())
}

/// The conversation that a running Copilot CLI of this process group shows.
pub(crate) fn shown(state_root: &Path, group: u32) -> Option<String> {
    let shown = storage::listed(&conversations(state_root)).filter_map(|conversation| {
        let id = storage::conversation_id(conversation.file_name().to_str()?).ok()?;
        let locks = locks(&conversation.path()).filter(|(pid, _)| storage::is_in(group, *pid));
        let entered = locks.filter_map(|(_, lock)| lock.metadata().ok()?.modified().ok());
        let entered = entered.max()?;
        let events = fs::metadata(conversation.path().join(EVENTS));
        let written = events.and_then(|events| events.modified());
        Some((written.map_or(entered, |written| written.max(entered)), id))
    });
    let (_, id) = shown.max_by_key(|(written, _)| *written)?;
    Some(id)
}

/// What the Copilots that have a conversation open left there, with the process of each. One that was
/// killed leaves it too.
fn locks(conversation: &Path) -> impl Iterator<Item = (u32, fs::DirEntry)> + use<> {
    storage::listed(conversation).filter_map(|entry| {
        let name = entry.file_name();
        let pid = name.to_str()?.strip_circumfix("inuse.", ".lock")?;
        Some((pid.parse().ok().filter(|pid| *pid != 0)?, entry))
    })
}

fn works_in(directory: &Path, mut file: File, conversation: &File) -> Result<(), String> {
    let head = storage::read(&mut file, MAX_HEAD_BYTES);
    let head = head.map_err(|error| error.to_string())?;
    let mut records = storage::lines(&head).take(50).filter_map(storage::record);
    let start = records.find(|record| record["type"] == "session.start");
    let start = start.unwrap_or_default();
    let cwd = start["data"]["context"]["cwd"].as_str().map(str::to_owned);
    let cwd = cwd
        .or_else(|| workspace(conversation))
        .ok_or("Copilot conversation activity has no working directory")?;
    if storage::canonical_directory(&cwd)? != directory {
        return Err("Copilot activity record belongs to another working directory".to_owned());
    }
    Ok(())
}

/// The folder that the conversation names beside its record.
fn workspace(conversation: &File) -> Option<String> {
    let mut file = storage::open_file(conversation, "workspace.yaml").ok()?;
    let bytes = storage::read(&mut file, MAX_HEAD_BYTES + 1).ok()?;
    if bytes.len() as u64 > MAX_HEAD_BYTES {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    let mut directories = text.lines().take(40).filter_map(|line| {
        let cwd = line.trim().strip_prefix("cwd:")?;
        Some(cwd.trim().trim_matches(['"', '\'']))
    });
    let cwd = directories.find(|cwd| !cwd.is_empty())?;
    Some(cwd.to_owned())
}
