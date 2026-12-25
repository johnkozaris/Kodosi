//! Copilot's own index of its conversations, a database that Kodosi only reads.

use std::{io::ErrorKind, path::Path, time::Duration};

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Transaction, params, types::Value};

use super::{
    super::{
        page::{Page, changed, too_many},
        storage::{self, MAX_DIRECTORY_ENTRIES, unknown},
    },
    EVENTS, conversations,
};
use crate::{
    Result,
    provider::{ConversationListPage, ConversationRef, Provider},
};

const FILE: &str = "session-store.db";
const COLUMNS: [&str; 5] = ["id", "cwd", "summary", "created_at", "updated_at"];
const MOST_TITLE_BYTES: usize = 1024;

fn open(state_root: &Path) -> Result<Connection> {
    let path = state_root.join(FILE);
    if !std::fs::symlink_metadata(&path)?.is_file() {
        return Err(unknown("the index of Copilot is no file"));
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_PRIVATE_CACHE;
    let connection = Connection::open_with_flags(path, flags).map_err(unknown)?;
    connection
        .busy_timeout(Duration::from_millis(250))
        .map_err(unknown)?;
    connection
        .execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")
        .map_err(unknown)?;
    let columns = connection
        .prepare("SELECT name FROM pragma_table_info('sessions')")
        .and_then(|mut statement| {
            let names = statement.query_map([], |row| row.get::<_, String>(0))?;
            names.collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(unknown)?;
    if !COLUMNS
        .iter()
        .all(|required| columns.iter().any(|column| column == required))
    {
        return Err(unknown("the index of Copilot has other columns"));
    }
    Ok(connection)
}

/// Where a conversation worked.
pub(super) fn directory(state_root: &Path, id: &str) -> Result<String> {
    let connection = open(state_root)?;
    let directory: Option<String> = connection
        .query_row(
            "SELECT CASE WHEN length(CAST(cwd AS BLOB)) BETWEEN 1 AND 4096 THEN cwd ELSE NULL END
             FROM sessions WHERE id = ? LIMIT 1",
            [id],
            |row| row.get(0),
        )
        .optional()
        .map_err(unknown)?
        .flatten();
    directory
        .ok_or_else(|| unknown("the index of Copilot does not say where this conversation ran"))
}

pub(in super::super) fn list(
    state_root: &Path,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
    budget: usize,
) -> Result<ConversationListPage> {
    if !state_root.join(FILE).try_exists()? {
        return match cursor {
            Some(_) => Err(changed()),
            None => Ok(ConversationListPage::default()),
        };
    }
    let mut connection = open(state_root)?;
    let conversations = match kodosi_os::fs::open_dir(&conversations(state_root)) {
        Ok(folder) => folder,
        Err(error) if error.kind() == ErrorKind::NotFound && cursor.is_none() => {
            return Ok(ConversationListPage::default());
        }
        Err(error) => return Err(error.into()),
    };
    let directory = directory.map(Path::to_string_lossy);
    let transaction = connection.transaction().map_err(unknown)?;
    let key = row_key(&transaction)?;
    let mut details = transaction
        .prepare(&format!(
            "SELECT cwd, substr(summary, 1, {MOST_TITLE_BYTES}), substr(created_at, 1, 128), substr(updated_at, 1, 128)
             FROM sessions WHERE {key} = ?1 AND id = ?2 AND (?3 IS NULL OR cwd = ?3)"
        ))
        .map_err(unknown)?;

    let mut page = Page::new(budget);
    let found = newest_first(&transaction, key, directory.as_deref(), cursor)?;
    for (index, (id, key)) in found.into_iter().enumerate() {
        if index >= MAX_DIRECTORY_ENTRIES {
            return Err(too_many());
        }
        let is_kept = || {
            let folder = kodosi_os::fs::open_dir_beneath(&conversations, &id)?;
            kodosi_os::fs::open_file_beneath(&folder, EVENTS)
        };
        if storage::conversation_id(&id).is_err() || is_kept().is_err() {
            continue;
        }
        if page.len() == limit {
            return Ok(page.more(Provider::Copilot));
        }
        let (working_directory, title, created_at, updated_at) = details
            .query_row(params![key, id, directory], |row| row.try_into())
            .map_err(unknown)?;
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
            title.truncate(title.floor_char_boundary(MOST_TITLE_BYTES));
        }
        if !page.add(item)? {
            return Ok(page.more(Provider::Copilot));
        }
    }
    Ok(page.end(Provider::Copilot, None))
}

/// The column that finds a row again at once.
fn row_key(transaction: &Transaction<'_>) -> Result<&'static str> {
    let without_rowid = transaction
        .query_row(
            "SELECT wr FROM pragma_table_list('sessions') WHERE schema = 'main'",
            [],
            |row| row.get::<_, bool>(0),
        )
        .map_err(unknown)?;
    Ok(if without_rowid { "id" } else { "_rowid_" })
}

/// The conversations of a folder, or of all, after the one that the last page ended with.
fn newest_first(
    transaction: &Transaction<'_>,
    key: &str,
    directory: Option<&str>,
    after: Option<&str>,
) -> Result<Vec<(String, Value)>> {
    let time = "COALESCE(updated_at, created_at, '')";
    let anchor = after.map(|id| {
        transaction.query_row(
            &format!("SELECT {time} FROM sessions WHERE id = ?1 AND (?2 IS NULL OR cwd = ?2)"),
            params![id, directory],
            |row| row.get::<_, String>(0),
        )
    });
    let anchor = anchor.transpose().map_err(|_| changed())?;
    let mut candidates = transaction
        .prepare(&format!(
            "SELECT id, {key}
             FROM sessions
             WHERE (?1 IS NULL OR cwd = ?1)
               AND octet_length(cwd) BETWEEN 1 AND 4096
               AND octet_length(id) = 36
               AND (?2 IS NULL OR {time} < ?2 OR ({time} = ?2 AND id > ?3))
             ORDER BY {time} DESC, id ASC
             LIMIT ?4"
        ))
        .map_err(unknown)?;
    let most = MAX_DIRECTORY_ENTRIES as i64 + 1;
    let rows = candidates.query_map(params![directory, anchor, after, most], |row| {
        row.try_into()
    });
    let rows = rows.and_then(Iterator::collect::<rusqlite::Result<Vec<_>>>);
    rows.map_err(unknown)
}
