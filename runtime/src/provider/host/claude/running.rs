//! What each Claude Code of an account writes about itself while it runs, and which conversation it
//! has open.

use std::{
    fs::{self, File},
    io::ErrorKind,
    path::Path,
};

use serde_json::Value;

use super::{
    super::{
        still_open,
        storage::{self, unknown},
    },
    file,
};
use crate::{Error, Result, check::invalid};

const MAX_RECORD_BYTES: u64 = 256 * 1024;
const TAIL_BYTES: u64 = 1024 * 1024;

/// Refuses a conversation that is open, or that works in another folder.
pub(in super::super) fn closed(state_root: &Path, directory: &Path, id: &str) -> Result<()> {
    file(state_root, directory, id)?;
    for record in records(state_root)? {
        let record = record?;
        if conversation(&record) != Some(id) {
            continue;
        }
        let (Some(cwd), Some(pid)) = (record["cwd"].as_str(), pid(&record)) else {
            return Err(unknown("Claude does not say where this conversation runs"));
        };
        if storage::canonical_directory(cwd)? != directory {
            return invalid("Claude activity record belongs to another working directory");
        }
        if kodosi_os::process::is_running(pid) {
            return Err(Error::Refused(still_open()));
        }
    }
    Ok(())
}

/// The conversation that a running Claude Code of this process group shows.
pub(crate) fn shown(state_root: &Path, group: u32) -> Option<String> {
    let mut records = records(state_root).ok()?.into_iter().flatten();
    records.find_map(|record| {
        let shown = pid(&record).is_some_and(|pid| storage::is_in(group, pid));
        storage::conversation_id(conversation(&record).filter(|_| shown)?).ok()
    })
}

/// The session in the background that goes on with a conversation.
pub(crate) fn background(state_root: &Path, folder: Option<&Path>, id: &str) -> Option<String> {
    folder
        .and_then(|folder| continuation(state_root, folder, id))
        .or_else(|| is_job(state_root, id).then(|| id.to_owned()))
}

fn continuation(state_root: &Path, folder: &Path, id: &str) -> Option<String> {
    let folder = storage::canonical_directory(folder.to_str()?).ok()?;
    let mut file = file(state_root, &folder, id).ok()?;
    let (end, _) = storage::read_end(&mut file, TAIL_BYTES).ok()?;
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

fn is_job(state_root: &Path, id: &str) -> bool {
    let records = records(state_root).unwrap_or_default();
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

fn records(state_root: &Path) -> Result<Vec<Result<Value>>> {
    let root = state_root.join("sessions");
    let entries = match fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let directory = kodosi_os::fs::open_dir(&root)?;
    let entries = entries.take(storage::MAX_DIRECTORY_ENTRIES + 1).enumerate();
    let records = entries.filter_map(|(index, entry)| {
        if index == storage::MAX_DIRECTORY_ENTRIES {
            return Some(Err(unknown("too many records of running sessions")));
        }
        let name = match entry {
            Ok(entry) => entry.file_name(),
            Err(error) => return Some(Err(error.into())),
        };
        let extension = Path::new(&name).extension();
        let is_record = extension.is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        Some(record(&directory, name.to_str().filter(|_| is_record)?))
    });
    Ok(records.collect())
}

fn record(root: &File, name: &str) -> Result<Value> {
    let mut file = storage::open_file(root, name)?;
    let bytes = storage::read(&mut file, MAX_RECORD_BYTES + 1)?;
    if bytes.len() as u64 > MAX_RECORD_BYTES {
        return Err(unknown("the record of a running session is too long"));
    }
    serde_json::from_slice(&bytes).map_err(unknown)
}
