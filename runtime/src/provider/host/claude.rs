//! What Claude Code writes down: a file for each conversation, in a folder for each project.

mod running;

use std::{
    cmp::Reverse,
    fs::{self, File},
    io::{ErrorKind, Seek as _},
    path::{Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use super::{
    page::Page,
    storage::{self, MAX_DIRECTORY_ENTRIES},
};
use crate::provider::{ConversationListPage, ConversationRef, Provider};

pub(super) use running::closed;
pub(crate) use running::{background, shown};

const MAX_FILES: usize = 20_000;
const MAX_FILES_PER_PAGE: usize = 128;
const MAX_IDENTITY_BYTES: u64 = 16 * 1024;
const MAX_CATALOG_BYTES: u64 = MAX_IDENTITY_BYTES * 2 + 1;

fn projects(state_root: &Path) -> PathBuf {
    state_root.join("projects")
}

/// The name of the folder for a project. Two projects can share one.
pub(super) fn folder_of(directory: &Path) -> Result<String, String> {
    let value = directory
        .to_str()
        .ok_or_else(|| "Working directory must be UTF-8".to_owned())?;
    let mut name = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            name.push(character);
        } else {
            name.extend(std::iter::repeat_n('-', character.len_utf16()));
        }
    }
    Ok(name)
}

/// Whether Claude Code wrote this conversation down.
pub(crate) fn keeps(state_root: &Path, id: &str) -> bool {
    let record = format!("{id}.jsonl");
    let mut folders = storage::listed(&projects(state_root));
    folders.any(|project| project.path().join(&record).is_file())
}

pub(super) fn file(state_root: &Path, directory: &Path, id: &str) -> Result<File, String> {
    let project = storage::open_directory(&projects(state_root), &folder_of(directory)?)?;
    let mut file = storage::open_file(&project, &format!("{id}.jsonl"))?;
    let head = storage::read(&mut file, MAX_IDENTITY_BYTES)
        .map_err(|error| format!("Could not read conversation identity: {error}"))?;
    if directory_in(&head)?.as_deref() != Some(directory) {
        return Err("Claude conversation does not belong to this working directory".to_owned());
    }
    file.rewind().map_err(|error| error.to_string())?;
    Ok(file)
}

/// Where the conversation worked, by the first records that say it.
fn directory_in(head: &[u8]) -> Result<Option<PathBuf>, String> {
    let mut records = storage::lines(head).take(32).filter_map(storage::record);
    let directory = records.find_map(|record| {
        let cwd = record["cwd"].as_str()?;
        Some(storage::canonical_directory(cwd))
    });
    directory.transpose()
}

/// A file of a conversation. Copies of one can lie in several projects.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Transcript<'a> {
    id: String,
    updated: Reverse<SystemTime>,
    project: &'a str,
}

pub(super) fn list(
    state_root: &Path,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let root = projects(state_root);
    let folders = match directory {
        Some(directory) => vec![folder_of(directory)?],
        None => all_folders(&root)?,
    };
    let mut files = Vec::new();
    for project in &folders {
        transcripts_in(&root, project, &mut files)?;
    }
    let only = directory.filter(|_| !files.is_empty());
    let only = only
        .map(|_| storage::open_directory(&root, &folders[0]))
        .transpose()?;
    // Keep copies together so a damaged copy cannot hide the original or
    // cause the same conversation cursor to repeat across pages.
    files.sort_unstable();
    let mut conversations: Vec<_> = files.chunk_by(|a, b| a.id == b.id).collect();
    conversations.sort_unstable_by_key(|copies| (copies[0].updated, &copies[0].id));
    let start = match cursor {
        None => 0,
        Some(id) => conversations
            .iter()
            .position(|copies| copies[0].id == id)
            .map(|index| index + 1)
            .ok_or("History changed; reload the list")?,
    };
    let mut page = Page::new(budget);
    let mut remaining = MAX_FILES_PER_PAGE;
    let mut last = None;
    for copies in &conversations[start..] {
        if copies.len() > remaining || page.len() == limit {
            if last.is_none() {
                return Err("Too many copies of one conversation; choose a folder".into());
            }
            return Ok(page.end(Provider::Claude, last));
        }
        let id = copies[0].id.as_str();
        let name = format!("{id}.jsonl");
        for copy in *copies {
            remaining -= 1;
            let file = match &only {
                Some(folder) => storage::open_file(folder, &name),
                None => storage::open_file(&storage::open_directory(&root, copy.project)?, &name),
            };
            if let Ok(mut file) = file
                && let Some(item) = described(&mut file, id)
                && directory.is_none_or(|dir| dir == Path::new(&item.working_directory))
            {
                if !page.add(item)? {
                    return Ok(page.end(Provider::Claude, last));
                }
                break;
            }
        }
        last = Some(id);
    }
    Ok(page.end(Provider::Claude, None))
}

fn all_folders(root: &Path) -> Result<Vec<String>, String> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut folders = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES {
            return Err("Too many history folders; choose a folder".into());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.file_type().map_err(|error| error.to_string())?;
        if kind.is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            folders.push(name);
        }
    }
    Ok(folders)
}

fn transcripts_in<'a>(
    root: &Path,
    project: &'a str,
    files: &mut Vec<Transcript<'a>>,
) -> Result<(), String> {
    let entries = match fs::read_dir(root.join(project)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    for (index, entry) in entries.enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES || files.len() >= MAX_FILES {
            return Err("Too many history files; choose a folder".into());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name();
        let id = name.to_str().and_then(|name| name.strip_suffix(".jsonl"));
        let Some(id) = id.and_then(|id| storage::conversation_id(id).ok()) else {
            continue;
        };
        if let Ok(metadata) = entry.metadata()
            && metadata.is_file()
        {
            let updated = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            files.push(Transcript {
                id,
                updated: Reverse(updated),
                project,
            });
        }
    }
    Ok(())
}

pub(super) fn described(file: &mut File, id: &str) -> Option<ConversationRef> {
    let metadata = file.metadata().ok()?;
    let split = metadata.len() > MAX_CATALOG_BYTES;
    let most = if split {
        MAX_IDENTITY_BYTES
    } else {
        MAX_CATALOG_BYTES
    };
    let head = storage::read(file, most).ok()?;
    let identity = &head[..head.len().min(MAX_IDENTITY_BYTES as usize)];
    let directory = directory_in(identity).ok()??;
    let mut end = Vec::new();
    if split {
        (end, _) = storage::read_end(file, MAX_IDENTITY_BYTES + 1).ok()?;
    }

    // The end may start within a record.
    let records = storage::lines(&head).chain(storage::lines(&end).skip(1));
    let (mut custom, mut automatic, mut summary, mut prompt) = (None, None, None, None);
    for record in records.filter_map(storage::record) {
        let label = |key: &str| record[key].as_str().and_then(label);
        custom = label("customTitle").or(custom);
        automatic = label("aiTitle").or(automatic);
        summary = label("summary").or(summary);
        prompt = prompt.or_else(|| self::label(&said(&record)?));
    }
    Some(ConversationRef {
        provider: Provider::Claude,
        native_conversation_id: id.to_owned(),
        working_directory: directory.to_string_lossy().into_owned(),
        title: custom.or(automatic).or(summary).or(prompt),
        title_names: false,
        created_at: metadata.created().ok().and_then(storage::timestamp),
        updated_at: metadata.modified().ok().and_then(storage::timestamp),
    })
}

fn label(text: &str) -> Option<String> {
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then(|| title.chars().take(160).collect())
}

/// What the person wrote, when the record is a message of theirs.
pub(super) fn said(record: &Value) -> Option<String> {
    if record["isMeta"] == true || record["isCompactSummary"] == true {
        return None;
    }
    let content = match record["type"].as_str()? {
        "user" => &record["message"]["content"],
        // Claude stores mid-turn prompts alongside task notifications and other attachments.
        "attachment" => {
            let item = &record["attachment"];
            if item["type"] != "queued_command"
                || item["commandMode"] != "prompt"
                || item["origin"]["kind"] != "human"
                || record["isSidechain"] == true
            {
                return None;
            }
            &item["prompt"]
        }
        _ => return None,
    };
    let text = super::decode::text_content(content);
    is_prompt(&text).then_some(text)
}

/// Whether a person can have written this. Claude Code gives its own words the same place.
pub(crate) fn is_prompt(text: &str) -> bool {
    let text = text.trim_start();
    if text.is_empty() || text.starts_with("[Request interrupted") {
        return false;
    }
    let Some(rest) = text.strip_prefix('<') else {
        return true;
    };
    let name = rest
        .split(|c: char| c == '>' || c.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    !name.starts_with("local-command")
        && !matches!(
            name,
            "command-name"
                | "command-message"
                | "command-args"
                | "bash-input"
                | "bash-stdout"
                | "bash-stderr"
                | "task-notification"
                | "teammate-message"
                | "system-reminder"
                | "ide_opened_file"
                | "ide_selection"
        )
}
