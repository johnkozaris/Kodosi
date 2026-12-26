//! What Codex tells of its conversations. Its own server answers, because the form of its files
//! changes with its versions.

mod running;

use std::{
    path::Path,
    time::{Duration, SystemTime},
};

use serde_json::{Value, json};

use super::{
    decode::{self, each},
    page::{Page, label},
    storage, unreadable,
};
use crate::{
    Result,
    agents::Launcher,
    chat::{in_words, relay},
    check::invalid,
    provider::{ConversationListPage, ConversationPage, ConversationRef, Provider},
};

pub(crate) use running::{keeps, shown};

async fn ask(launcher: &Launcher, method: &str, params: Value) -> Result<Value> {
    let answer = launcher.ask_codex(method, params).await;
    answer.map_err(unreadable)
}

/// The conversations of a person. Codex leaves out those of its helpers and of `codex exec` by itself.
pub(super) async fn list(
    launcher: &Launcher,
    directory: Option<&Path>,
    cursor: Option<&str>,
    limit: usize,
) -> Result<ConversationListPage> {
    let asked = json!({
        "cwd": directory.map(Path::to_string_lossy),
        "cursor": cursor,
        "limit": limit,
        "sortKey": "updated_at",
        // Of every model provider, not only of the one that is set now.
        "modelProviders": [],
    });
    let found = ask(launcher, "thread/list", asked).await?;
    let mut page = Page::default();
    for item in each(&found["data"]).filter_map(described) {
        page.add(item);
    }
    Ok(ConversationListPage {
        items: page.items,
        next_cursor: found["nextCursor"].as_str().map(str::to_owned),
    })
}

fn described(thread: &Value) -> Option<ConversationRef> {
    let at = |key: &str| {
        let since = Duration::from_secs(thread[key].as_u64()?);
        storage::timestamp(SystemTime::UNIX_EPOCH + since)
    };
    // Where its model gives no title, Codex cuts the name out of what it got, our own words too.
    let name = thread["name"]
        .as_str()
        .filter(|name| !name.contains(relay::PREFIX))
        .and_then(label);
    let first_words = || label(&in_words(thread["preview"].as_str()?));
    Some(ConversationRef {
        provider: Provider::Codex,
        native_conversation_id: storage::conversation_id(thread["id"].as_str()?).ok()?,
        working_directory: thread["cwd"].as_str()?.to_owned(),
        title: name.or_else(first_words),
        title_names: false,
        created_at: at("createdAt"),
        updated_at: at("updatedAt"),
    })
}

/// The conversation, which has to belong to this folder.
pub(super) async fn conversation(launcher: &Launcher, directory: &Path, id: &str) -> Result<Value> {
    let mut read = ask(launcher, "thread/read", json!({"threadId": id})).await?;
    let thread = read["thread"].take();
    let folder = thread["cwd"].as_str().map(storage::canonical_directory);
    if folder.transpose()?.as_deref() != Some(directory) {
        return invalid("Codex conversation does not belong to this working directory");
    }
    Ok(thread)
}

/// What was said before this place, or last.
pub(super) async fn page(
    launcher: &Launcher,
    directory: &Path,
    id: &str,
    before: Option<&str>,
) -> Result<ConversationPage> {
    let thread = conversation(launcher, directory, id).await?;
    // Codex refuses the items of its older conversations, and tells only their turns.
    let (method, limit) = if thread["historyMode"] == "paginated" {
        ("thread/items/list", 100)
    } else {
        ("thread/turns/list", 20)
    };
    let asked = json!({
        "threadId": id,
        "cursor": before,
        "limit": limit,
        "sortDirection": "desc",
        "itemsView": "full",
    });
    let found = ask(launcher, method, asked).await?;
    let file = tokio::fs::metadata(thread["path"].as_str().unwrap_or_default()).await;
    Ok(ConversationPage {
        entries: decode::codex(&found["data"]),
        next_before: found["nextCursor"].as_str().map(str::to_owned),
        source_file_bytes: file.ok().map(|file| file.len()),
        degraded_reason: None,
    })
}
