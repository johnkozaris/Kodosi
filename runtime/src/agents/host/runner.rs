use std::path::Path;

use super::{
    Agent, AgentAccount, AgentCatalog, Installed, UsageLimit, accounts,
    manage::{self, AgentManager},
    shell,
};

pub(super) async fn installed(
    home: &Path,
    facts: &shell::Facts,
    manager: &AgentManager,
) -> Installed {
    let (cursor, opencode) = tokio::join!(
        manager.answer(home, facts, Agent::Cursor, "--help"),
        manager.installed_version(home, facts, Agent::Opencode)
    );
    Installed {
        cursor_plugins: cursor.is_some_and(|help| help.contains("--plugin-dir")),
        opencode_version: manage::major_of(opencode.as_deref()),
    }
}

pub(super) async fn catalog_from_facts(
    home: &Path,
    facts: &shell::Facts,
    manager: &AgentManager,
) -> Result<(AgentCatalog, Installed), String> {
    let folder = home.to_owned();
    let found = facts.clone();
    let (catalog, installed) = tokio::join!(
        tokio::task::spawn_blocking(move || accounts::catalog(&folder, &found)),
        installed(home, facts, manager)
    );
    catalog
        .map(|catalog| (catalog, installed))
        .map_err(|error| format!("Agent discovery failed: {error}"))
}

pub async fn executable(shell: &Path, program: &str) -> Option<std::path::PathBuf> {
    shell::facts(shell, false).await.executable(program)
}

pub(crate) struct Runner {
    pub program: std::path::PathBuf,
    pub path: Option<std::ffi::OsString>,
    pub variables: Vec<(String, String)>,
}

pub(crate) async fn runner(
    shell: &Path,
    home: &Path,
    agent: Agent,
    account: &AgentAccount,
) -> Option<Runner> {
    let facts = shell::facts(shell, false).await;
    let program = facts.executable(agent.program())?;
    let variables = match (agent.home(), account.folder_in(home)) {
        (Some((_, variable)), Some(folder)) if account.command.starts_with("env ") => {
            vec![(variable.to_owned(), folder.to_string_lossy().into_owned())]
        }
        (Some((_, variable)), _) => facts
            .variable(variable)
            .map_or_default(|value| vec![(variable.to_owned(), value.to_owned())]),
        (None, _) => Vec::new(),
    };
    Some(Runner {
        program,
        path: facts.path,
        variables,
    })
}

pub(super) async fn add_account(
    home: &Path,
    agent: Agent,
    name: &str,
    taken: Vec<String>,
) -> Result<AgentAccount, crate::text::Text> {
    let home = home.to_owned();
    let name = name.to_owned();
    tokio::task::spawn_blocking(move || accounts::add(&home, agent, &name, &taken))
        .await
        .map_err(|error| {
            crate::text::Text::plain(format!("Kodosi could not make the account: {error}"))
        })?
}

pub(crate) fn account_command(agent: Agent, home: &Path, folder: &Path) -> String {
    agent
        .home()
        .filter(|(usual, _)| folder != home.join(usual))
        .and_then(|(_, variable)| accounts::home_command(variable, folder, agent.program()))
        .unwrap_or_else(|| agent.program().to_owned())
}

impl AgentAccount {
    pub(crate) fn folder_in(&self, home: &Path) -> Option<std::path::PathBuf> {
        let folder = self.folder.as_deref()?;
        Some(folder.strip_prefix('~').map_or_else(
            || folder.into(),
            |rest| home.join(rest.trim_start_matches(['/', '\\'])),
        ))
    }
}

impl UsageLimit {
    pub(crate) fn active_at(&self, now_ms: u64) -> bool {
        self.resets_at_ms.is_none_or(|reset| reset > now_ms)
    }
}
