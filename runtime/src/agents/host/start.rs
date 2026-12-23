//! The line that starts an agent as the person chose it, or like one that runs.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::{Map, Value};

use super::{
    Agent, AgentAccount, AgentInfo, AgentModels, AgentPick, AgentSettings, AgentStart, Launcher,
    Output, Permissions, QuietHold, accounts, as_shell_word, quiet,
};

pub(crate) struct Launch {
    pub(crate) line: String,
    pub(crate) chat: bool,
    /// Its settings stay quiet while the program of the line runs.
    pub(crate) quiet: Option<QuietHold>,
    pub(crate) copilot_home: Option<PathBuf>,
    pub(crate) opens_in: Option<Agent>,
}

pub(crate) struct RunningAgent {
    pub(crate) agent: Agent,
    pub(crate) account_folder: Option<PathBuf>,
    pub(crate) settings: Option<AgentSettings>,
    pub(crate) pending: Option<AgentSettings>,
}

impl RunningAgent {
    /// An empty name says that it runs without one.
    fn start(self, accounts: &[AgentAccount], home: &Path) -> AgentStart {
        let known = self.settings.is_some();
        let pending = self.pending.unwrap_or_default();
        let now = self.settings.unwrap_or_default().changed(&pending);
        let all_known = known || pending.model.is_some();
        let said = |value: Option<String>| value.or_else(|| all_known.then(String::new));
        let account = self
            .account_folder
            .and_then(|folder| accounts.get(accounts::place(accounts, home, &folder)));
        AgentStart {
            agent: self.agent,
            account: account.map(|account| account.name.clone()),
            model: said(now.model),
            effort: said(now.effort),
            context: said(now.context),
            permissions: now.permissions,
            output: now.output,
            fast: now.fast.or(known.then_some(false)),
            chat: None,
        }
    }
}

impl AgentStart {
    fn named(&self) -> [Option<&str>; 3] {
        [&self.model, &self.effort, &self.context].map(Option::as_deref)
    }
}

impl Launcher {
    pub(crate) async fn start_like(self: &Arc<Self>, running: RunningAgent) -> AgentStart {
        let catalog = self.known_catalog(false).await;
        let info = catalog.info(running.agent);
        let start = running.start(info.map_or(&[], |info| &info.accounts), &self.home);
        let models = self.known_models(start.agent, start.model.as_deref()).await;
        let saved = self.chosen().choice.pick(start.agent);
        // What the agent has no more gives way to the last choice.
        let (settled, _) = settle(&models, &saved, start.named());
        let [model, effort, context] = settled.map(|name| Some(name.unwrap_or_default()));
        AgentStart {
            model,
            effort,
            context,
            ..start
        }
    }

    pub(crate) async fn line(
        self: &Arc<Self>,
        start: &AgentStart,
        name: &str,
    ) -> Result<Launch, String> {
        let agent = start.agent;
        let can_start = |info: &&AgentInfo| {
            let account = start.account.as_deref();
            info.installed && account.is_none_or(|name| info.account_named(name).is_ok())
        };
        let mut catalog = self.known_catalog(false).await;
        if catalog.info(agent).filter(can_start).is_none() {
            catalog = self.known_catalog(true).await;
        }
        let info = catalog.info(agent).filter(|info| info.installed);
        let info = info.ok_or_else(|| {
            format!(
                "{} is not installed. Install it with: {}",
                agent.label(),
                agent.known().install
            )
        })?;

        let before = self.chosen();
        let saved = before.choice.pick(agent);
        let last = [&saved.model, &saved.effort, &saved.context].map(Option::as_deref);
        let mut wanted = start.named().into_iter().zip(last);
        let models = if wanted.any(|(named, last)| named.or(last).is_some_and(|id| !id.is_empty()))
        {
            self.known_models(agent, start.model.as_deref()).await
        } else {
            AgentModels::default()
        };
        let (account, pick) = picked(info, &models, &saved, start)?;
        let in_chat = start.chat.unwrap_or(saved.chat);
        let served = in_chat && agent.runs_in_chat();
        let line = start_line(&pick, &account.command, name, served, &self.shell);
        let copilot_home = account
            .folder_in(&self.home)
            .filter(|_| agent == Agent::Copilot);
        let quiet_settings = copilot_home
            .as_deref()
            .filter(|_| pick.output == Some(Output::Quiet))
            .and_then(quiet::settings_file);
        self.keep(
            &before,
            AgentPick {
                fast: false,
                ..pick
            },
        );
        self.saved().await;
        Ok(Launch {
            line: agent.with_context(&line, &self.notes()),
            chat: served,
            quiet: self.quiet.hold(quiet_settings).await,
            copilot_home,
            opens_in: (info.chat && in_chat).then_some(agent),
        })
    }
}

/// The model, the effort and the context window that a start names, and else those that the person
/// chose last, while the agent has them. Beside them the first name that the agent does not have.
pub(super) fn settle(
    models: &AgentModels,
    saved: &AgentPick,
    [model, effort, context]: [Option<&str>; 3],
) -> ([Option<String>; 3], Option<String>) {
    let mut missing = None;
    let mut choose = |named: Option<&str>, last: &Option<String>, has: &[&str], what, here, all| {
        let is_there = |id: &&str| has.contains(id);
        let named = named.filter(|id| {
            let good = id.is_empty() || is_there(id);
            if !good && missing.is_none() {
                missing = Some(lacks(saved.agent, &format!("{what} {id}{here}"), all, has));
            }
            good
        });
        let chosen = named.or(last.as_deref()).filter(is_there);
        chosen.map(str::to_owned)
    };

    let has: Vec<_> = models.models.iter().map(|own| own.id.as_str()).collect();
    let model = choose(model, &saved.model, &has, "model", "", "Models");
    let own = models
        .models
        .iter()
        .find(|own| Some(&own.id) == model.as_ref());

    let efforts = models.efforts.iter().map(|own| &own.id);
    let efforts = efforts.filter(|id| own.is_none_or(|model| model.efforts.contains(id)));
    let has: Vec<_> = efforts.map(String::as_str).collect();
    let effort = choose(effort, &saved.effort, &has, "effort", " here", "Efforts");

    let contexts = own.into_iter().flat_map(|model| &model.contexts);
    let has: Vec<_> = contexts.map(|own| own.id.as_str()).collect();
    let (what, all) = ("context window", "Context windows");
    let context = choose(context, &saved.context, &has, what, " here", all);
    ([model, effort, context], missing)
}

/// What a start picks, each part of which the agent has to have.
fn picked<'a>(
    info: &'a AgentInfo,
    models: &AgentModels,
    saved: &AgentPick,
    start: &AgentStart,
) -> Result<(&'a AgentAccount, AgentPick), String> {
    let (agent, known) = (info.agent, info.agent.known());
    let account = match &start.account {
        Some(name) => info.account_named(name)?,
        None => info
            .usual_account(saved)
            .ok_or_else(|| format!("{} has no account.", agent.label()))?,
    };
    let ([model, effort, context], missing) = settle(models, saved, start.named());
    if let Some(missing) = missing {
        return Err(missing);
    }
    let permissions = start
        .permissions
        .unwrap_or_else(|| known.permissions_of(saved));
    if known.permissions.start(permissions).is_none() {
        let what = format!("permissions {}", permissions.name());
        let has: Vec<_> = info.permissions.iter().map(|own| own.name()).collect();
        return Err(lacks(agent, &what, "Permissions", &has));
    }
    let output = start.output.unwrap_or_else(|| known.output_of(saved));
    if known.output.start(output).is_none() {
        let what = format!("output {}", output.name());
        let has: Vec<_> = info.outputs.iter().map(|own| own.name()).collect();
        return Err(lacks(agent, &what, "Outputs", &has));
    }
    let fast = start.fast.unwrap_or_else(|| known.fast_of(saved));
    if fast && known.fast.start(true).is_none() {
        return Err(format!("{} has no fast mode.", agent.label()));
    }
    let pick = AgentPick {
        agent,
        account: Some(account.name.clone()),
        model,
        effort,
        context,
        permissions: Some(permissions),
        output: Some(output),
        fast,
        chat: saved.chat,
    };
    Ok((account, pick))
}

pub(super) fn lacks(agent: Agent, what: &str, all: &str, has: &[&str]) -> String {
    let has = if has.is_empty() {
        "none".to_owned()
    } else {
        has.join(", ")
    };
    format!("{} has no {what}. {all}: {has}.", agent.label())
}

/// The line for the person's shell. A `served` agent answers the chat in place of its terminal.
fn start_line(pick: &AgentPick, command: &str, name: &str, served: bool, shell: &Path) -> String {
    let (agent, known) = (pick.agent, pick.agent.known());
    let quoted = |words: &[&str]| -> Vec<_> {
        let words = words.iter().map(|word| as_shell_word(shell, word));
        words.collect()
    };
    let mut chosen = agent.model_words(&AgentSettings {
        model: pick.model.clone(),
        effort: pick.effort.clone(),
        context: pick.context.clone(),
        ..AgentSettings::default()
    });
    if let Some((flag, _)) = known.name_flag
        && let Some(name) = agent.conversation_name(name)
        && !crate::names::is_generated(name)
    {
        chosen.push(format!("{flag} {}", as_shell_word(shell, name)));
    }
    let mode = pick
        .permissions
        .and_then(|mode| known.permissions.start(mode));
    let mode = mode.unwrap_or_default();
    let words = if served {
        let session = server_mode(pick.permissions);
        let server = if session.is_empty() { mode } else { &[] };
        let server_line = ["--".to_owned(), command.to_owned(), "acp".to_owned()];
        [
            vec!["kodosi acp".to_owned()],
            chosen,
            quoted(session),
            server_line.to_vec(),
            quoted(server),
        ]
        .concat()
    } else {
        let output = pick.output.and_then(|output| known.output.start(output));
        let fast = known.fast.start(pick.fast);
        let modes = [
            mode,
            output.unwrap_or_default(),
            fast.unwrap_or_default(),
            known.always,
        ];
        let command = vec![command.to_owned()];
        match one_settings(&modes) {
            Some((others, settings)) => {
                let settings = quoted(&["--settings", &settings]);
                [command, chosen, quoted(&others), settings].concat()
            }
            None => [command, chosen, quoted(&modes.concat())].concat(),
        }
    };
    words.join(" ")
}

/// How Kodosi's server starts a conversation with these permissions. Others are for the agent itself.
pub(super) fn server_mode(permissions: Option<Permissions>) -> &'static [&'static str] {
    match permissions {
        Some(Permissions::Ask) => &["--mode="],
        Some(Permissions::Auto) => &["--mode", "auto"],
        Some(Permissions::Unrestricted) | None => &[],
    }
}

/// Antigravity CLI takes only its last `--settings`, so several become one after the other words.
fn one_settings(modes: &[&[&'static str]]) -> Option<(Vec<&'static str>, String)> {
    let (settings, others): (Vec<_>, Vec<_>) = modes
        .iter()
        .partition(|words| words.first() == Some(&"--settings"));
    let read = |words: &&[&str]| serde_json::from_str::<Map<String, Value>>(words.get(1)?).ok();
    let all: Map<_, _> = settings.iter().filter_map(read).flatten().collect();
    (settings.len() > 1).then(|| (others.concat(), Value::Object(all).to_string()))
}
