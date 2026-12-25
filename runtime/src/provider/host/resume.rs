//! Which conversations are open now, and whether a saved one can go on in a new session.

use std::{
    ffi::OsStr,
    fs::{self, File},
    io,
    path::Path,
};

use serde_json::Value;

use super::storage;
use crate::provider::Provider;

const MAX_CLAUDE_STATE_BYTES: u64 = 256 * 1024;
const CLAUDE_TAIL_BYTES: u64 = 1024 * 1024;
const MAX_COPILOT_HEAD_BYTES: u64 = 64 * 1024;
const MAX_COPILOT_TAIL_BYTES: u64 = 1024 * 1024;

pub(super) fn ensure_inactive(
    state_root: &Path,
    provider: Provider,
    directory: &Path,
    id: &str,
    file: File,
) -> Result<(), String> {
    match provider {
        Provider::Claude => claude_inactive(state_root, directory, id),
        Provider::Copilot => {
            let root = storage::transcript_root(state_root, provider);
            copilot_inactive(directory, file, &storage::open_directory(&root, id)?)
        }
    }
}

fn claude_inactive(state_root: &Path, directory: &Path, id: &str) -> Result<(), String> {
    for record in claude_records(state_root)? {
        let record = record?;
        if conversation(&record) != Some(id) {
            continue;
        }
        let cwd = record["cwd"]
            .as_str()
            .ok_or("Claude activity record has no working directory")?;
        if storage::canonical_directory(cwd)? != directory {
            return Err("Claude activity record belongs to another working directory".to_owned());
        }
        let pid = pid(&record).ok_or("Claude conversation activity is unknown")?;
        if kodosi_os::process::is_running(pid) {
            return Err(
                "Claude conversation may already be open; close it before resuming".to_owned(),
            );
        }
    }
    Ok(())
}

/// The conversation that a running Claude Code of this process group shows.
pub(crate) fn claude_shown(state_root: &Path, group: u32) -> Option<String> {
    let mut records = claude_records(state_root).ok()?.into_iter().flatten();
    records.find_map(|record| {
        let shown = pid(&record).is_some_and(|pid| is_in(group, pid));
        storage::conversation_id(conversation(&record).filter(|_| shown)?).ok()
    })
}

/// Whether Claude Code wrote this conversation down.
pub(crate) fn claude_keeps(state_root: &Path, id: &str) -> bool {
    let record = format!("{id}.jsonl");
    let projects = storage::transcript_root(state_root, Provider::Claude);
    storage::listed(&projects).any(|project| project.path().join(&record).is_file())
}

/// The session in the background that goes on with a conversation of Claude Code.
pub(crate) fn claude_background(
    state_root: &Path,
    folder: Option<&Path>,
    id: &str,
) -> Option<String> {
    folder
        .and_then(|folder| claude_continuation(state_root, folder, id))
        .or_else(|| claude_job(state_root, id).then(|| id.to_owned()))
}

fn claude_continuation(state_root: &Path, folder: &Path, id: &str) -> Option<String> {
    let folder = storage::canonical_directory(folder.to_str()?).ok()?;
    let mut file = storage::conversation_file(state_root, Provider::Claude, &folder, id).ok()?;
    let (end, _) = storage::read_end(&mut file, CLAUDE_TAIL_BYTES).ok()?;
    for record in storage::lines(&end).rev().filter_map(storage::record) {
        match record["type"].as_str() {
            Some("continued-in") => {
                let id = record["continuedInSessionId"].as_str()?;
                return storage::conversation_id(id).ok();
            }
            Some("user" | "assistant") => return None,
            _ => {}
        }
    }
    None
}

fn claude_job(state_root: &Path, id: &str) -> bool {
    let records = claude_records(state_root).unwrap_or_default();
    records.into_iter().flatten().any(|record| {
        let kind = record["kind"].as_str();
        conversation(&record) == Some(id)
            && kind.is_some_and(|kind| kind != "interactive")
            && pid(&record).is_some_and(kodosi_os::process::is_running)
    })
}

fn conversation(record: &Value) -> Option<&str> {
    let id = record["sessionId"].as_str();
    id.or_else(|| record["session_id"].as_str())
}

fn pid(record: &Value) -> Option<u32> {
    let pid = u32::try_from(record["pid"].as_u64()?).ok();
    pid.filter(|pid| *pid != 0)
}

fn is_in(group: u32, pid: u32) -> bool {
    pid == group || kodosi_pty::process_group(pid) == Some(group)
}

/// What each Claude Code of this account wrote about itself while it runs.
fn claude_records(state_root: &Path) -> Result<Vec<Result<Value, String>>, String> {
    let root = state_root.join("sessions");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(format!(
                "Could not inspect Claude conversation activity: {error}"
            ));
        }
    };
    let directory = kodosi_os::fs::open_dir(&root).map_err(|error| error.to_string())?;
    let entries = entries.take(storage::MAX_DIRECTORY_ENTRIES + 1).enumerate();
    let records = entries.filter_map(|(index, entry)| {
        if index == storage::MAX_DIRECTORY_ENTRIES {
            return Some(Err(
                "Claude conversation activity exceeds its entry limit".to_owned()
            ));
        }
        let name = match entry {
            Ok(entry) => entry.file_name(),
            Err(error) => return Some(Err(error.to_string())),
        };
        let extension = Path::new(&name).extension();
        let is_record = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        Some(claude_record(
            &directory,
            name.to_str().filter(|_| is_record)?,
        ))
    });
    Ok(records.collect())
}

fn claude_record(root: &File, name: &str) -> Result<Value, String> {
    let mut file = storage::open_file(root, name)?;
    let bytes = storage::read(&mut file, MAX_CLAUDE_STATE_BYTES + 1);
    let bytes = bytes.map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_CLAUDE_STATE_BYTES {
        return Err("Claude activity record exceeds its byte limit".to_owned());
    }
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("Could not read Claude conversation activity: {error}"))
}

/// The conversation that a running Copilot CLI of this process group shows.
pub(crate) fn copilot_shown(state_root: &Path, group: u32) -> Option<String> {
    let root = storage::transcript_root(state_root, Provider::Copilot);
    let shown = storage::listed(&root).filter_map(|conversation| {
        let id = storage::conversation_id(conversation.file_name().to_str()?).ok()?;
        let locks = storage::listed(&conversation.path())
            .filter(|entry| copilot_lock(&entry.file_name()).is_some_and(|pid| is_in(group, pid)));
        let entered = locks.filter_map(|lock| lock.metadata().ok()?.modified().ok());
        let entered = entered.max()?;
        let events = fs::metadata(conversation.path().join("events.jsonl"));
        let written = events.and_then(|events| events.modified());
        Some((written.map_or(entered, |written| written.max(entered)), id))
    });
    let (_, id) = shown.max_by_key(|(written, _)| *written)?;
    Some(id)
}

fn copilot_lock(name: &OsStr) -> Option<u32> {
    let pid = name.to_str()?.strip_circumfix("inuse.", ".lock")?;
    pid.parse().ok().filter(|pid| *pid != 0)
}

fn copilot_inactive(directory: &Path, mut file: File, conversation: &File) -> Result<(), String> {
    let head = storage::read(&mut file, MAX_COPILOT_HEAD_BYTES);
    let head = head.map_err(|error| error.to_string())?;
    let mut records = storage::lines(&head).take(50).filter_map(storage::record);
    let start = records.find(|record| record["type"] == "session.start");
    let start = start.unwrap_or_default();
    let cwd = start["data"]["context"]["cwd"].as_str().map(str::to_owned);
    let cwd = cwd
        .or_else(|| copilot_workspace_directory(conversation))
        .ok_or("Copilot conversation activity has no working directory")?;
    if storage::canonical_directory(&cwd)? != directory {
        return Err("Copilot activity record belongs to another working directory".to_owned());
    }
    let end = storage::read_end(&mut file, MAX_COPILOT_TAIL_BYTES);
    let (end, is_whole) = end.map_err(|error| error.to_string())?;
    if !is_whole && !end.contains(&b'\n') {
        return Err("Copilot activity record exceeds its byte limit".to_owned());
    }
    let mut lines = storage::lines(&end).rev();
    let last = lines.find(|line| !line.iter().all(u8::is_ascii_whitespace));
    let last = last.and_then(storage::record).unwrap_or_default();
    if last["type"] != "session.shutdown" {
        return Err("Copilot conversation may still be open; close it before resuming".to_owned());
    }
    Ok(())
}

fn copilot_workspace_directory(conversation: &File) -> Option<String> {
    let mut file = storage::open_file(conversation, "workspace.yaml").ok()?;
    let bytes = storage::read(&mut file, MAX_COPILOT_HEAD_BYTES + 1).ok()?;
    if bytes.len() as u64 > MAX_COPILOT_HEAD_BYTES {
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
