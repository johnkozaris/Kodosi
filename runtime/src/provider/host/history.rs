use std::{cmp::Reverse, fs, path::Path, time::SystemTime};

use super::{
    page::{self, Page},
    storage,
};
use crate::provider::{ConversationListPage, ConversationRef, Provider};

const MAX_TRANSCRIPTS_PER_PAGE: usize = 128;
const MAX_PAGE_BYTES: usize = 512 * 1024;

pub(super) fn discover(
    state_root: &Path,
    provider: Provider,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    let default_limit = if directory.is_some() { 50 } else { 30 };
    let limit = storage::bounded("limit", limit.unwrap_or(default_limit), 100)?;
    let budget = storage::bounded("maxBytes", max_bytes.unwrap_or(128 * 1024), MAX_PAGE_BYTES)?;
    let after = page::after(cursor, provider)?;
    match provider {
        Provider::Claude => claude(state_root, directory, after, limit, budget),
        Provider::Copilot => copilot(state_root, directory, after, limit, budget),
    }
}

fn copilot(
    state_root: &Path,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let Some(mut connection) = storage::copilot_index(state_root)? else {
        if cursor.is_some() {
            return Err("History changed; reload the list".into());
        }
        return Ok(ConversationListPage::default());
    };
    let root = storage::transcript_root(state_root, Provider::Copilot);
    let transcripts = match kodosi_os::fs::open_dir(&root) {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound && cursor.is_none() => {
            return Ok(ConversationListPage::default());
        }
        Err(error) => return Err(format!("Copilot history unavailable: {error}")),
    };

    let directory = directory.map(Path::to_string_lossy);
    let transaction = connection
        .transaction()
        .map_err(|error| error.to_string())?;
    let anchor = cursor
        .map(|id| {
            transaction.query_row(
                "SELECT COALESCE(updated_at, created_at, '') FROM sessions
                 WHERE id = ?1 AND (?2 IS NULL OR cwd = ?2)",
                rusqlite::params![id, directory],
                |row| row.get::<_, String>(0),
            )
        })
        .transpose()
        .map_err(|_| "History changed; reload the list")?;

    let without_rowid = transaction
        .query_row(
            "SELECT wr FROM pragma_table_list('sessions') WHERE schema = 'main'",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|error| error.to_string())?;
    let key = if without_rowid { "id" } else { "_rowid_" };
    let mut candidates = transaction
        .prepare(&format!(
            "SELECT id, {key}
             FROM sessions
             WHERE (?1 IS NULL OR cwd = ?1)
               AND octet_length(cwd) BETWEEN 1 AND 4096
               AND octet_length(id) = 36
               AND (?2 IS NULL OR COALESCE(updated_at, created_at, '') < ?2
                    OR (COALESCE(updated_at, created_at, '') = ?2 AND id > ?3))
             ORDER BY COALESCE(updated_at, created_at, '') DESC, id ASC
             LIMIT ?4"
        ))
        .map_err(|error| format!("Could not query Copilot conversations: {error}"))?;
    let rows = candidates
        .query_map(
            rusqlite::params![
                directory,
                anchor,
                cursor,
                storage::MAX_DIRECTORY_ENTRIES as i64 + 1
            ],
            |row| row.try_into(),
        )
        .map_err(|error| error.to_string())?;
    let mut details = transaction
        .prepare(&format!(
            "SELECT cwd, substr(summary, 1, 1024), substr(created_at, 1, 128), substr(updated_at, 1, 128)
             FROM sessions WHERE {key} = ?1 AND id = ?2 AND (?3 IS NULL OR cwd = ?3)"
        ))
        .map_err(|error| error.to_string())?;

    let mut page = Page::new(budget);
    for (index, row) in rows.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Copilot conversation index exceeds its entry limit".into());
        }
        let (id, key): (String, rusqlite::types::Value) = row.map_err(|error| error.to_string())?;
        if storage::validate_conversation_id(&id).is_err()
            || kodosi_os::fs::open_dir_beneath(&transcripts, &id)
                .and_then(|session| kodosi_os::fs::open_file_beneath(&session, "events.jsonl"))
                .is_err()
        {
            continue;
        }
        if page.len() == limit {
            return Ok(page.more(Provider::Copilot));
        }
        let (working_directory, title, created_at, updated_at) = details
            .query_row(rusqlite::params![key, id, directory], |row| row.try_into())
            .map_err(|error| error.to_string())?;
        let mut item = ConversationRef {
            provider: Provider::Copilot,
            native_conversation_id: id,
            working_directory,
            title,
            title_names: false,
            created_at,
            updated_at,
        };
        if let Some(title) = &mut item.title {
            title.truncate(title.floor_char_boundary(1024));
        }
        if !page.add(item)? {
            return Ok(page.more(Provider::Copilot));
        }
    }
    Ok(page.end(Provider::Copilot, None))
}

fn claude(
    state_root: &Path,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage, String> {
    let root = storage::transcript_root(state_root, Provider::Claude);
    let mut files = Vec::new();
    let projects = claude_projects(&root, directory)?;
    let mut selected = None;
    for project in &projects {
        let entries = match fs::read_dir(root.join(project)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.to_string()),
        };
        if directory.is_some() {
            selected = Some(storage::open_directory(&root, project)?);
        }
        for (index, entry) in entries.enumerate() {
            if index >= storage::MAX_DIRECTORY_ENTRIES || files.len() >= 20_000 {
                return Err("Too many history files; choose a folder".into());
            }
            let entry = entry.map_err(|error| error.to_string())?;
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|name| name.strip_suffix(".jsonl")) else {
                continue;
            };
            if storage::validate_conversation_id(id).is_err() {
                continue;
            }
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_file() {
                let updated = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                files.push((id.to_owned(), Reverse(updated), project));
            }
        }
    }
    // Keep copies together so a damaged copy cannot hide the original or
    // cause the same conversation cursor to repeat across pages.
    files.sort_unstable();
    let mut conversations: Vec<_> = files.chunk_by(|a, b| a.0 == b.0).collect();
    conversations.sort_unstable_by_key(|copies| (copies[0].1, &copies[0].0));
    let start = match cursor {
        None => 0,
        Some(id) => conversations
            .iter()
            .position(|copies| copies[0].0 == id)
            .map(|index| index + 1)
            .ok_or("History changed; reload the list")?,
    };
    let mut page = Page::new(budget);
    let mut remaining = MAX_TRANSCRIPTS_PER_PAGE;
    let mut last = None;
    for copies in &conversations[start..] {
        if copies.len() > remaining || page.len() == limit {
            if last.is_none() {
                return Err("Too many copies of one conversation; choose a folder".into());
            }
            return Ok(page.end(Provider::Claude, last));
        }
        let id = copies[0].0.as_str();
        let name = format!("{id}.jsonl");
        for (_, _, project) in *copies {
            remaining -= 1;
            let file = match &selected {
                Some(folder) => storage::open_file(folder, &name),
                None => storage::open_file(&storage::open_directory(&root, project)?, &name),
            };
            if let Ok(mut file) = file
                && let Some(item) = storage::claude_conversation(&mut file, id)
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

fn claude_projects(root: &Path, directory: Option<&Path>) -> Result<Vec<String>, String> {
    if let Some(directory) = directory {
        return Ok(vec![storage::encoded_claude_directory(directory)?]);
    }
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let mut projects = Vec::new();
    for (index, entry) in entries.enumerate() {
        if index >= storage::MAX_DIRECTORY_ENTRIES {
            return Err("Too many history folders; choose a folder".into());
        }
        let entry = entry.map_err(|error| error.to_string())?;
        if entry
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
            && let Ok(name) = entry.file_name().into_string()
        {
            projects.push(name);
        }
    }
    Ok(projects)
}
