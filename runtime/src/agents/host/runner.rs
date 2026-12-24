//! How Kodosi itself starts the program of an agent with one of its accounts.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

use super::shell::{self, Facts};
use crate::agents::{Agent, AgentAccount};

/// How Kodosi itself starts the program of an agent with one of its accounts.
pub(crate) struct Runner {
    pub program: PathBuf,
    pub path: Option<OsString>,
    pub variables: Vec<(String, String)>,
}

impl Runner {
    /// With the account that the person's shell uses.
    pub(super) fn usual(facts: &Facts, agent: Agent) -> Option<Self> {
        let runner = Self {
            program: facts.executable(agent.program())?,
            path: facts.path.clone(),
            variables: Vec::new(),
        };
        let variable = agent.known().home.map(|(_, variable)| variable);
        Some(match variable.and_then(|name| facts.variable(name)) {
            Some(folder) => runner.with_account(agent, folder),
            None => runner,
        })
    }

    pub(super) fn with_account(mut self, agent: Agent, folder: &str) -> Self {
        let home = agent.known().home;
        self.variables = home
            .map(|(_, variable)| (variable.to_owned(), folder.to_owned()))
            .into_iter()
            .collect();
        self
    }
}

pub(crate) async fn runner(
    shell: &Path,
    home: &Path,
    agent: Agent,
    account: &AgentAccount,
) -> Option<Runner> {
    let facts = shell::facts(shell, false).await;
    let runner = Runner::usual(&facts, agent)?;
    let own_folder = account.command.starts_with("env ");
    Some(match account.folder_in(home).filter(|_| own_folder) {
        Some(folder) => runner.with_account(agent, &folder.to_string_lossy()),
        None => runner,
    })
}
