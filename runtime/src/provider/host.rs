//! The saved conversations of the agents, as the agents wrote or tell them. Nothing here writes to them.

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
use crate::{Error, Result, agents::Launcher, text::Text};

pub(crate) use claude::{
    background as claude_background, keeps as claude_keeps, shown as claude_shown,
};
pub(crate) use codex::{keeps as codex_keeps, shown as codex_shown};
pub(crate) use copilot::shown as copilot_shown;
use decode::{Preview, Record};

/// Another agent, or this one elsewhere, goes on with the conversation.
pub(crate) fn still_open() -> Text {
    text!("This conversation is still open. Close it there first, then resume it here.")
}

/// A person hears one sentence for all that Kodosi cannot read of what an agent saved.
fn unreadable(error: Error) -> Error {
    match error {
        Error::Io(_) | Error::Other(_) => Error::Text(text!(
            "Kodosi cannot read what this agent saved: {error}",
            error = Text::plain(error.to_string())
        )),
        known => known,
    }
}

/// Reads files beside the caller.
async fn beside<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let done = tokio::task::spawn_blocking(work).await;
    let done = done.map_err(|error| Error::Other(error.to_string()));
    done.flatten().map_err(unreadable)
}

/// The folder of the account that the agent has in the person's shell.
async fn state_root(launcher: &Launcher, provider: Provider) -> Result<PathBuf> {
    let root = launcher.shell_account(provider.agent()).await;
    root.ok_or_else(|| Error::Invalid("This agent keeps no conversations".to_owned()))
}

pub(crate) async fn discover_history(
    launcher: &Launcher,
    provider: Provider,
    directory: Option<&str>,
    cursor: Option<&str>,
) -> Result<ConversationListPage> {
    let directory = directory.map(storage::canonical_directory).transpose()?;
    let limit = if directory.is_some() { 50 } else { 30 };
    let list = match provider {
        Provider::Codex => {
            return codex::list(launcher, directory.as_deref(), cursor, limit).await;
        }
        Provider::Claude => claude::list,
        Provider::Copilot => copilot::list,
    };
    let after = page::after(cursor, provider)?.map(str::to_owned);
    let root = state_root(launcher, provider).await?;
    beside(move || list(&root, directory.as_deref(), after.as_deref(), limit)).await
}

pub(crate) async fn read(
    launcher: &Launcher,
    provider: Provider,
    working_directory: &str,
    native_conversation_id: &str,
    before: Option<&str>,
) -> Result<ConversationPage> {
    let directory = storage::canonical_directory(working_directory)?;
    let id = storage::conversation_id(native_conversation_id)?;
    let (open, record): (fn(&Path, &Path, &str) -> Result<File>, Record) = match provider {
        Provider::Codex => return codex::page(launcher, &directory, &id, before).await,
        Provider::Claude => (claude::file, Preview::claude),
        Provider::Copilot => (copilot::file, Preview::copilot),
    };
    let before = before.map(str::to_owned);
    let root = state_root(launcher, provider).await?;
    beside(move || {
        let file = open(&root, &directory, &id)?;
        read::page(file, record, before.as_deref(), read::PAGE)
    })
    .await
}

/// Refuses a conversation that worked in another folder, or that is open. Codex says itself that
/// one is open, and waits until it is closed there.
pub(crate) async fn validate_resume(
    launcher: &Launcher,
    provider: Provider,
    directory: &Path,
    native_conversation_id: &str,
) -> Result<()> {
    let id = storage::conversation_id(native_conversation_id)?;
    let closed = match provider {
        Provider::Codex => {
            return codex::conversation(launcher, directory, &id)
                .await
                .map(drop);
        }
        Provider::Claude => claude::closed,
        Provider::Copilot => copilot::closed,
    };
    let directory = directory.to_owned();
    let root = state_root(launcher, provider).await?;
    beside(move || closed(&root, &directory, &id)).await
}

pub(crate) async fn inspect(
    launcher: &Launcher,
    provider: Provider,
    working_directory: Option<&str>,
) -> Result<ProviderInfo> {
    let directory = working_directory.map(storage::canonical_directory);
    let directory = directory.transpose()?;
    let program = launcher.program(provider.agent()).await;
    let root = state_root(launcher, provider).await?;
    beside(move || {
        let folder = directory.as_deref();
        Ok(config::inspect(&root, provider, folder, program))
    })
    .await
}
