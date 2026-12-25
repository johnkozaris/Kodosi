//! The saved conversations of the agents, as the agents wrote them. Nothing here writes to them.

mod claude;
mod codex;
mod config;
mod copilot;
mod decode;
mod page;
mod read;
mod storage;
#[cfg(test)]
mod tests;

use std::{
    fs::File,
    path::{Path, PathBuf},
};

use super::{ConversationListPage, ConversationPage, Provider, ProviderInfo};
use crate::{Error, Result, text::Text};

pub(crate) use claude::{
    background as claude_background, is_prompt as claude_prompt, keeps as claude_keeps,
    shown as claude_shown,
};
pub(crate) use codex::{keeps as codex_keeps, shown as codex_shown};
pub(crate) use copilot::shown as copilot_shown;

/// Another agent, or this one elsewhere, goes on with the conversation.
pub(crate) fn still_open() -> Text {
    text!("This conversation is still open. Close it there first, then resume it here.")
}

/// Reads files beside the caller. A person hears one sentence for all that an agent wrote in a form
/// that Kodosi does not know.
async fn beside<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let done = tokio::task::spawn_blocking(work).await;
    let done = done
        .map_err(|error| Error::Other(error.to_string()))
        .flatten();
    done.map_err(|error| match error {
        Error::Io(_) | Error::Other(_) => Error::Text(text!(
            "Kodosi cannot read what this agent saved: {error}",
            error = Text::plain(error.to_string())
        )),
        known => known,
    })
}

pub async fn discover_history(
    state_root: &Path,
    provider: Provider,
    directory: Option<&str>,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage> {
    let state_root = state_root.to_owned();
    let (directory, cursor) = (directory.map(str::to_owned), cursor.map(str::to_owned));
    beside(move || {
        let directory = directory.as_deref().map(storage::canonical_directory);
        let directory = directory.transpose()?;
        let folder = directory.as_deref();
        let limit = limit.unwrap_or(if folder.is_some() { 50 } else { 30 });
        let limit = storage::bounded("limit", limit, 100)?;
        let budget = max_bytes.unwrap_or(128 * 1024);
        let budget = storage::bounded("maxBytes", budget, 512 * 1024)?;
        let after = page::after(cursor.as_deref(), provider)?;
        match provider {
            Provider::Claude => claude::list(&state_root, folder, after, limit, budget),
            Provider::Copilot => copilot::list(&state_root, folder, after, limit, budget),
        }
    })
    .await
}

fn file_of(state_root: &Path, provider: Provider, directory: &Path, id: &str) -> Result<File> {
    match provider {
        Provider::Claude => claude::file(state_root, directory, id),
        Provider::Copilot => copilot::file(state_root, directory, id),
    }
}

pub async fn read(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
    before_byte: Option<u64>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationPage> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    beside(move || {
        let file = file_of(&state_root, provider, &directory, &id)?;
        read::page(file, provider, before_byte, limit, max_bytes)
    })
    .await
}

pub async fn validate_resume(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
) -> Result<PathBuf> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    beside(move || {
        let file = file_of(&state_root, provider, &directory, &id)?;
        match provider {
            Provider::Claude => claude::closed(&state_root, &directory, &id)?,
            Provider::Copilot => copilot::closed(&state_root, &directory, &id, file)?,
        }
        Ok(directory)
    })
    .await
}

pub async fn inspect(
    state_root: &Path,
    provider: Provider,
    working_directory: Option<&str>,
    executable: Option<PathBuf>,
) -> Result<ProviderInfo> {
    let state_root = state_root.to_owned();
    let directory = working_directory.map(storage::canonical_directory);
    let directory = directory.transpose()?;
    beside(move || {
        let folder = directory.as_deref();
        Ok(config::inspect(&state_root, provider, folder, executable))
    })
    .await
}

pub fn state_root(home: &Path, provider: Provider) -> Result<PathBuf> {
    storage::provider_root(home, provider)
}
