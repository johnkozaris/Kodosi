//! Which conversation a running Codex shows, by the files that it holds.

use std::{
    collections::HashSet,
    io::{BufRead as _, BufReader, Read as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use super::super::storage;

const SESSIONS: &str = "sessions";
const WRITER_LOCKS: &str = "thread-writer-locks";
const MAX_RECORD_BYTES: u64 = 1024 * 1024;

struct Thread {
    id: String,
    cwd: Option<String>,
    written: SystemTime,
}

pub(crate) fn shown(root: &Path, group: u32, folder: Option<&Path>) -> Option<String> {
    let root = kodosi_os::fs::canonicalize(root).ok()?;
    let (sessions, locks) = (root.join(SESSIONS), root.join(WRITER_LOCKS));
    let mut held = kodosi_pty::open_files(group).unwrap_or_default();
    held.retain(|file| file.starts_with(&sessions) || file.starts_with(&locks));
    if held.is_empty() {
        return live_conversation(&root, folder?);
    }
    let threads = held.iter().filter_map(|file| thread(file));
    let newest = threads.max_by_key(|thread| thread.written)?;
    Some(newest.id)
}

/// The conversation in this folder that some Codex writes, when there is only one.
fn live_conversation(root: &Path, folder: &Path) -> Option<String> {
    let folder = kodosi_os::fs::canonicalize(folder).ok()?;
    let live = storage::listed(&root.join(WRITER_LOCKS)).filter_map(|lock| {
        storage::conversation_id(lock.file_name().to_str()?.strip_suffix(".lock")?).ok()
    });
    let is_here = |thread: &Thread| {
        let cwd = thread.cwd.as_deref().map(Path::new);
        let cwd = cwd.and_then(|cwd| kodosi_os::fs::canonicalize(cwd).ok());
        cwd.is_some_and(|cwd| cwd == folder)
    };
    let files = rollouts(&root.join(SESSIONS), live.collect());
    let threads = files.iter().filter_map(|file| thread(file)).filter(is_here);
    let ids: HashSet<_> = threads.map(|thread| thread.id).collect();
    let mut ids = ids.into_iter();
    let id = ids.next()?;
    ids.next().is_none().then_some(id)
}

/// Whether Codex wrote this conversation down.
pub(crate) fn keeps(root: &Path, id: &str) -> bool {
    !rollouts(&root.join(SESSIONS), HashSet::from([id.to_owned()])).is_empty()
}

fn rollouts(sessions: &Path, mut ids: HashSet<String>) -> Vec<PathBuf> {
    let days = folders(sessions)
        .into_iter()
        .flat_map(|year| folders(&year))
        .flat_map(|month| folders(&month));
    let mut found = Vec::new();
    for day in days {
        if ids.is_empty() {
            break;
        }
        let files = storage::listed(&day).map(|entry| entry.path());
        let of_those =
            |path: &PathBuf| rollout_thread(path).is_some_and(|thread| ids.contains(thread));
        let rollouts: Vec<_> = files.filter(of_those).collect();
        for id in rollouts.iter().filter_map(|path| rollout_thread(path)) {
            ids.remove(id);
        }
        found.extend(rollouts);
    }
    found
}

fn folders(parent: &Path) -> Vec<PathBuf> {
    let folders = storage::listed(parent)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path());
    let mut folders: Vec<_> = folders.collect();
    folders.sort_unstable_by(|left, right| right.cmp(left));
    folders
}

fn rollout_thread(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let name = name.strip_circumfix("rollout-", ".jsonl")?;
    let ids = name.get(19..)?.strip_prefix('-')?;
    Some(ids.split_once('_').map_or(ids, |(thread, _)| thread))
}

fn thread(path: &Path) -> Option<Thread> {
    rollout_thread(path)?;
    let folder = kodosi_os::fs::open_dir(path.parent()?).ok()?;
    let file = storage::open_file(&folder, path.file_name()?.to_str()?).ok()?;
    let written = file.metadata().ok()?.modified().ok()?;
    let mut first = Vec::new();
    BufReader::new(file.take(MAX_RECORD_BYTES))
        .read_until(b'\n', &mut first)
        .ok()?;
    let record = storage::record(&first).filter(|record| record["type"] == "session_meta")?;
    let meta = &record["payload"];
    // A thread that another one started names it, or has a source of its own form.
    if !meta["parent_thread_id"].is_null() || !meta.get("source").is_none_or(Value::is_string) {
        return None;
    }
    Some(Thread {
        id: storage::conversation_id(meta["id"].as_str()?).ok()?,
        cwd: meta["cwd"].as_str().map(str::to_owned),
        written,
    })
}
