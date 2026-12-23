//! The agents of this computer that can work for Dosi, and how one is prepared to start.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    agents::{self, Agent, Launcher},
    dosi::{AGENTS, DosiAgent},
};

pub(crate) type Answer<T> = futures_util::future::BoxFuture<'static, T>;

pub(crate) trait Runners: Send + Sync {
    fn installed(&self) -> Answer<Vec<DosiAgent>>;
    fn runner(&self, agent: Agent, account: String) -> Answer<Result<agents::Runner, String>>;
}

pub(crate) struct Installed {
    pub launcher: Arc<Launcher>,
    pub shell: PathBuf,
    pub home: PathBuf,
}

impl Runners for Installed {
    fn installed(&self) -> Answer<Vec<DosiAgent>> {
        let launcher = Arc::clone(&self.launcher);
        Box::pin(async move { installed(&launcher.catalog().await) })
    }

    fn runner(&self, agent: Agent, account: String) -> Answer<Result<agents::Runner, String>> {
        let launcher = Arc::clone(&self.launcher);
        let (shell, home) = (self.shell.clone(), self.home.clone());
        Box::pin(async move { prepare(&launcher, &shell, &home, agent, &account).await })
    }
}

pub(super) fn installed(catalog: &agents::AgentCatalog) -> Vec<DosiAgent> {
    AGENTS
        .into_iter()
        .map(|agent| DosiAgent {
            agent,
            installed: catalog
                .agents
                .iter()
                .any(|info| info.agent == agent && info.installed),
        })
        .collect()
}

async fn prepare(
    launcher: &Arc<Launcher>,
    shell: &Path,
    home: &Path,
    agent: Agent,
    account: &str,
) -> Result<agents::Runner, String> {
    let find = |catalog: &agents::AgentCatalog| {
        let info = catalog
            .agents
            .iter()
            .find(|info| info.agent == agent)
            .filter(|info| info.installed)
            .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))?;
        info.account_named(account).cloned()
    };
    let catalog = launcher.known_catalog(false).await;
    let account = match find(&catalog) {
        Ok(account) => account,
        Err(_) => find(&launcher.known_catalog(true).await)?,
    };
    agents::runner(shell, home, agent, &account)
        .await
        .ok_or_else(|| format!("{} is not installed on this computer.", agent.label()))
}
