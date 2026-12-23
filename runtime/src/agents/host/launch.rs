//! The agents of this computer: what is installed, what each of them has, and what the person
//! chose last.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::{
    AccountUsage, Agent, AgentAccount, AgentCatalog, AgentChoice, AgentChoiceChange, AgentModels,
    AgentModelsReply, AgentPick, Installed, Notes, accounts,
    kept::{Kept, KeptBy, lock},
    manage::{Current, Program, Tasks, major_of},
    models,
    quiet::QuietSettings,
    shell,
    start::settle,
};
use crate::{runtime::saver::Saver, text::Text};

const FILE: &str = "launcher.json";
const CATALOG_LIFE: Duration = Duration::from_secs(30);

/// Asks the agents and the shell, and keeps what they said.
pub struct Launcher {
    pub(super) home: PathBuf,
    /// Whether this home belongs to this host, so that it may put something into it.
    pub(super) manages_home: bool,
    pub(super) shell: PathBuf,
    pub(super) notes: PathBuf,
    saved: Mutex<Saved>,
    saver: Saver,
    pub(super) catalog: Kept<(AgentCatalog, Installed)>,
    pub(super) models: KeptBy<Agent, AgentModels>,
    pub(super) plans: KeptBy<(Agent, AgentAccount), Option<AccountUsage>>,
    /// What each program printed for an argument.
    pub(super) answers: KeptBy<(Agent, &'static str), (Program, Option<String>)>,
    /// The version that comes after the installed one.
    pub(super) newest: KeptBy<Agent, (Current, Option<String>)>,
    pub(super) tasks: watch::Sender<Tasks>,
    pub(super) quiet: Arc<QuietSettings>,
    codex_servers: OnceLock<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Saved {
    #[serde(flatten)]
    pub choice: AgentChoice,
    plain_terminal: bool,
}

impl Saved {
    fn apply(&mut self, change: &AgentChoiceChange) {
        if let AgentChoiceChange::Tab { agent } = change {
            self.plain_terminal = agent.is_none();
        }
        self.choice.apply(change);
    }
}

impl Launcher {
    pub fn load(data_root: &Path, home: &Path, shell: &Path, manages_home: bool) -> Self {
        let (saved, saver) = Saver::load(data_root.join(FILE), "the launch choice");
        Self {
            home: home.to_owned(),
            manages_home,
            shell: shell.to_owned(),
            notes: super::notes_folder(data_root),
            saved: Mutex::new(saved),
            saver,
            catalog: Kept::default(),
            models: KeptBy::default(),
            plans: KeptBy::default(),
            answers: KeptBy::default(),
            newest: KeptBy::default(),
            tasks: watch::Sender::default(),
            quiet: QuietSettings::load(data_root),
            codex_servers: OnceLock::new(),
        }
    }

    pub(crate) fn serve_codex(&self, servers: String) {
        drop(self.codex_servers.set(servers));
    }

    pub(crate) fn notes(&self) -> Notes {
        Notes {
            shell: self.shell.clone(),
            folder: self.notes.clone(),
            installed: self.catalog.last().map_or_default(|(_, (_, has))| has),
            codex_servers: self.codex_servers.get().cloned(),
        }
    }

    /// What is installed now.
    pub async fn catalog(&self) -> AgentCatalog {
        let asked = Instant::now();
        let reading = self.catalog.get(|at, _| at >= asked, self.discover());
        let (catalog, _) = reading.await;
        AgentCatalog {
            choice: self.choice(),
            ..catalog
        }
    }

    /// What was installed lately. An older answer is good for now, and a newer one follows beside.
    pub(crate) async fn known_catalog(self: &Arc<Self>, refresh: bool) -> AgentCatalog {
        let Some((at, (catalog, _))) = self.catalog.last().filter(|_| !refresh) else {
            return self.catalog().await;
        };
        if at.elapsed() >= CATALOG_LIFE {
            let launcher = Arc::clone(self);
            tokio::spawn(async move {
                let fresh = |at: Instant, _: &_| at.elapsed() < CATALOG_LIFE;
                launcher.catalog.get(fresh, launcher.discover()).await;
            });
        }
        catalog
    }

    pub(super) async fn discover(&self) -> (AgentCatalog, Installed) {
        let facts = shell::facts(&self.shell, true).await;
        let (home, found) = (self.home.clone(), facts.clone());
        let (catalog, cursor, opencode) = tokio::join!(
            tokio::task::spawn_blocking(move || accounts::catalog(&home, &found)),
            self.answer(&facts, Agent::Cursor, "--help"),
            self.installed_version(&facts, Agent::Opencode),
        );
        let catalog = catalog.unwrap_or_else(|error| {
            tracing::error!(%error, "the agents of this computer were not read");
            self.catalog.last().map_or_default(|(_, (last, _))| last)
        });
        let installed = Installed {
            cursor_plugins: cursor.is_some_and(|help| help.contains("--plugin-dir")),
            opencode_version: major_of(opencode.as_deref()),
        };
        (catalog, installed)
    }

    pub async fn add_account(&self, agent: Agent, name: &str) -> Result<AgentAccount, Text> {
        let catalog = self.catalog().await;
        let accounts = catalog.info(agent).map_or(&[][..], |info| &info.accounts);
        let taken: Vec<_> = accounts.iter().map(|own| own.name.clone()).collect();
        let (home, name) = (self.home.clone(), name.to_owned());
        let adding =
            tokio::task::spawn_blocking(move || accounts::add(&home, agent, &name, &taken));
        let added = adding.await;
        self.catalog.forget().await;
        added.map_err(|error| Text::plain(format!("Kodosi could not make the account: {error}")))?
    }

    /// The place of the account with this folder in the list of the agent's accounts.
    pub(crate) async fn account_of(self: &Arc<Self>, agent: Agent, folder: &Path) -> Option<u8> {
        let mut place = None;
        for refresh in [false, true] {
            let catalog = self.known_catalog(refresh).await;
            let accounts = &catalog.info(agent)?.accounts;
            let found = accounts::place(accounts, &self.home, folder);
            place = Some(u8::try_from(found).unwrap_or(u8::MAX));
            if found < accounts.len() {
                break;
            }
        }
        place
    }

    pub async fn models(&self, agent: Agent, ask: bool) -> AgentModelsReply {
        // Antigravity CLI opens the browser to sign in when it runs without a sign-in, so it runs
        // for its models only when the person asks, and only a list that it gave counts.
        let asked = Instant::now();
        let has_models = |known: &AgentModels| !known.models.is_empty();
        let said = if agent != Agent::Antigravity {
            Some(self.read_models(agent, |at, _| at >= asked).await)
        } else if ask {
            let known = self.read_models(agent, |_, known| has_models(known));
            Some(known.await).filter(has_models)
        } else {
            self.said_models(agent)
        };
        let listed = said.is_some();
        let AgentModels { models, efforts } = said.unwrap_or_default();
        AgentModelsReply {
            models,
            efforts,
            choice: self.choice(),
            listed,
        }
    }

    /// The models that the agent named last, read again when `named` is not among them.
    pub(super) async fn known_models(&self, agent: Agent, named: Option<&str>) -> AgentModels {
        let asked = Instant::now();
        let is_listed = |known: &AgentModels| {
            named.is_none_or(|id| id.is_empty() || known.models.iter().any(|own| own.id == id))
        };
        self.read_models(agent, |at, known| at >= asked || is_listed(known))
            .await
    }

    async fn read_models(
        &self,
        agent: Agent,
        good: impl FnOnce(Instant, &AgentModels) -> bool,
    ) -> AgentModels {
        let reading = async {
            let facts = shell::facts(&self.shell, false).await;
            models::models(&facts, &self.home, agent).await
        };
        self.models.of(agent).get(good, reading).await
    }

    fn said_models(&self, agent: Agent) -> Option<AgentModels> {
        let (_, said) = self.models.of(agent).last()?;
        (agent != Agent::Antigravity || !said.models.is_empty()).then_some(said)
    }

    pub fn choose(&self, change: &AgentChoiceChange) {
        let mut saved = lock(&self.saved);
        saved.apply(change);
        self.saver.save_json(&*saved);
    }

    pub(super) fn chosen(&self) -> Saved {
        lock(&self.saved).clone()
    }

    /// Keeps what a start picked. What the person chose since `before` stays.
    pub(super) fn keep(&self, before: &Saved, pick: AgentPick) {
        let mut saved = lock(&self.saved);
        let agent = pick.agent;
        let tab = |saved: &Saved| (saved.choice.agent, saved.plain_terminal);
        if tab(&saved) == tab(before) {
            saved.apply(&AgentChoiceChange::Tab { agent: Some(agent) });
        }
        if saved.choice.pick(agent) == before.choice.pick(agent) {
            saved.apply(&AgentChoiceChange::Pick(pick));
        }
        self.saver.save_json(&*saved);
    }

    pub(crate) async fn saved(&self) {
        self.saver.saved().await;
    }

    /// What the person chose last, as far as the agents still have it.
    pub fn choice(&self) -> AgentChoice {
        let saved = self.chosen();
        let catalog = self.catalog.last().map(|(_, (catalog, _))| catalog);
        let info = |agent| catalog.as_ref().and_then(|catalog| catalog.info(agent));
        let first = Agent::ALL
            .into_iter()
            .find(|agent| info(*agent).is_some_and(|info| info.installed));
        let picks = Agent::ALL.into_iter().map(|agent| {
            let known = agent.known();
            let mut pick = saved.choice.pick(agent);
            pick.permissions = Some(known.permissions_of(&pick));
            pick.output = Some(known.output_of(&pick));
            pick.fast = known.fast_of(&pick);
            if let Some(info) = info(agent) {
                let account = info.usual_account(&pick);
                pick.account = account.map(|account| account.name.clone());
            }
            if let Some(models) = self.said_models(agent) {
                ([pick.model, pick.effort, pick.context], _) = settle(&models, &pick, [None; 3]);
            }
            pick
        });
        AgentChoice {
            picks: picks.collect(),
            agent: saved
                .choice
                .agent
                .or(first.filter(|_| !saved.plain_terminal)),
        }
    }
}

impl AgentChoice {
    pub(crate) fn pick(&self, agent: Agent) -> AgentPick {
        let saved = self.picks.iter().find(|pick| pick.agent == agent);
        saved.cloned().unwrap_or(AgentPick {
            agent,
            account: None,
            model: None,
            effort: None,
            context: None,
            permissions: None,
            output: None,
            fast: false,
            chat: agent.has_chat(),
        })
    }

    pub(crate) fn apply(&mut self, change: &AgentChoiceChange) {
        match change {
            AgentChoiceChange::Tab { agent } => self.agent = *agent,
            AgentChoiceChange::Pick(pick) => self.set(pick.clone()),
            AgentChoiceChange::View { chat } => {
                for agent in Agent::ALL.into_iter().filter(|agent| agent.has_chat()) {
                    let mut pick = self.pick(agent);
                    pick.chat = *chat;
                    self.set(pick);
                }
            }
        }
    }

    fn set(&mut self, pick: AgentPick) {
        let saved = self.picks.iter_mut().find(|own| own.agent == pick.agent);
        match saved {
            Some(saved) => *saved = pick,
            None => self.picks.push(pick),
        }
    }
}
