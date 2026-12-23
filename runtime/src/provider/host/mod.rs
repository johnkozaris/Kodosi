//! The saved conversations of the agents, as the agents wrote them. Nothing here writes to them.

mod codex;
mod config;
mod decode;
mod history;
mod page;
mod read;
mod resume;
mod storage;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

pub(crate) use decode::claude_prompt;

use super::*;

/// Reads files beside the caller. `what` names the work when it breaks off.
async fn beside<T: Send + 'static>(
    what: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| format!("{what} failed: {error}"))?
}

pub async fn discover_history(
    state_root: &Path,
    provider: Provider,
    directory: Option<&str>,
    cursor: Option<&str>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationListPage, String> {
    let state_root = state_root.to_owned();
    let (directory, cursor) = (directory.map(str::to_owned), cursor.map(str::to_owned));
    beside("History discovery", move || {
        let directory = directory.as_deref().map(storage::canonical_directory);
        let (directory, cursor) = (directory.transpose()?, cursor.as_deref());
        let folder = directory.as_deref();
        history::discover(&state_root, provider, folder, cursor, limit, max_bytes)
    })
    .await
}

pub async fn read(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
    before_byte: Option<u64>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationPage, String> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    beside("Conversation read", move || {
        let file = storage::conversation_file(&state_root, provider, &directory, &id)?;
        read::page(file, provider, before_byte, limit, max_bytes)
    })
    .await
}

pub async fn validate_resume(
    state_root: &Path,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
) -> Result<PathBuf, String> {
    let state_root = state_root.to_owned();
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    beside("Resume validation", move || {
        let file = storage::conversation_file(&state_root, provider, &directory, &id)?;
        resume::ensure_inactive(&state_root, provider, &directory, &id, file)?;
        Ok(directory)
    })
    .await
}

pub async fn inspect(
    state_root: &Path,
    provider: Provider,
    working_directory: Option<&str>,
    executable: Option<PathBuf>,
) -> Result<ProviderInfo, String> {
    let state_root = state_root.to_owned();
    let directory = working_directory.map(storage::canonical_directory);
    let directory = directory.transpose()?;
    beside("Provider configuration inspection", move || {
        let folder = directory.as_deref();
        Ok(config::inspect(&state_root, provider, folder, executable))
    })
    .await
}

pub fn state_root(home: &Path, provider: Provider) -> Result<PathBuf, String> {
    storage::provider_root(home, provider)
}

pub(crate) async fn shown_conversation(
    agent: Agent,
    root: PathBuf,
    group: u32,
    folder: Option<PathBuf>,
) -> Option<String> {
    tokio::task::spawn_blocking(move || match agent {
        Agent::Claude => resume::claude_conversation(&root, group),
        Agent::Codex => codex::conversation(&root, group, folder.as_deref()),
        Agent::Copilot => resume::copilot_conversation(&root, group),
        Agent::Cursor | Agent::Opencode | Agent::Antigravity => None,
    })
    .await
    .ok()
    .flatten()
}

pub(crate) async fn claude_background(
    root: PathBuf,
    folder: Option<PathBuf>,
    conversation: String,
) -> Option<String> {
    tokio::task::spawn_blocking(move || {
        folder
            .and_then(|folder| resume::claude_continuation(&root, &folder, &conversation))
            .or_else(|| resume::claude_job(&root, &conversation).then_some(conversation))
    })
    .await
    .ok()
    .flatten()
}
