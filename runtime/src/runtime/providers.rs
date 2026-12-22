//! The agents of this computer: what is installed, their models, plans and saved conversations.

use std::{path::Path, sync::Arc};

use serde_json::Value;
use uuid::Uuid;

use super::{Runtime, completion::Completion, creation::shell};
use crate::{
    Command, Error, Result,
    agents::Launcher,
    protocol::{SessionEntry, SessionStatus},
    provider,
};

fn folder_word(folder: &Path, home: Option<&Path>) -> String {
    if home == Some(folder) {
        return "~".to_owned();
    }
    folder.file_name().map_or_else(
        || folder.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

impl Runtime {
    pub(super) fn find_account(&mut self, id: Uuid, program: Option<&str>) {
        let Some(agent) = program.and_then(crate::agents::Agent::named) else {
            return;
        };
        let Some(local) = self.local.get(&id) else {
            return;
        };
        let terminal = local.terminal.clone();
        let launcher = Arc::clone(&self.launcher);
        let home = self.config.home.clone();
        self.spawn(async move {
            let foreground = terminal
                .foreground(agent.shown_variable())
                .await
                .unwrap_or_default();
            let outside = agent.started_without_note(
                &foreground.arguments,
                foreground.variable.as_deref(),
                &launcher.notes(),
            );
            let settings = agent.started_with(&foreground.arguments);
            let folder = agent.account_folder(&home, foreground.variable);
            let note = if agent == crate::agents::Agent::Copilot {
                folder.as_deref().and_then(|folder| {
                    let note = crate::agents::copilot_chat_note(folder);
                    if let Some(note) = &note {
                        tracing::warn!(%id, folder = %folder.display(), %note, "Copilot CLI chat cannot open");
                    }
                    note
                })
            } else {
                None
            };
            let account = match &folder {
                Some(folder) => launcher.account_of(agent, folder).await,
                None => None,
            };
            Completion::Account {
                id,
                group: foreground.group,
                account,
                folder,
                agent,
                outside,
                note,
                settings,
            }
        });
    }

    pub(super) fn tell_peers(&self, entries: &[SessionEntry]) {
        let home = kodosi_os::fs::home_dir().ok();
        let mut peers = entries
            .iter()
            .filter(|entry| !entry.hidden && entry.status == SessionStatus::Running)
            .filter_map(|entry| {
                let agent = crate::agents::Agent::named(entry.program.as_deref()?)?;
                let here = Uuid::parse_str(&entry.id).is_ok_and(|id| self.local.contains_key(&id));
                let place = if here {
                    entry
                        .working_dir
                        .as_deref()
                        .map_or_else(String::new, |folder| {
                            folder_word(Path::new(folder), home.as_deref())
                        })
                } else {
                    entry.host_name.clone().unwrap_or_default()
                };
                let shown = crate::chat::ChatPeer {
                    terminal: entry.id.clone(),
                    name: entry.name.clone(),
                    agent: agent.name().to_owned(),
                    place,
                };
                Some((!here, crate::chat::Peer::new(shown, agent)))
            })
            .collect::<Vec<_>>();
        peers.sort_by_cached_key(|(away, peer)| (*away, peer.shown.name.to_lowercase()));
        self.links
            .reach(peers.into_iter().map(|(_, peer)| peer).collect());
    }
}

async fn provider_reply(
    home: &Path,
    shell: &Path,
    launcher: &Arc<Launcher>,
    command: &Command,
) -> Result<Value> {
    match command {
        Command::InspectAgents { .. } => {
            return Ok(serde_json::to_value(
                launcher.catalog().await.map_err(Error::Invalid)?,
            )?);
        }
        Command::InspectAgentModels { agent, ask, .. } => {
            return Ok(serde_json::to_value(launcher.models(*agent, *ask).await)?);
        }
        Command::InspectAgentUpdates { force, .. } => {
            return Ok(serde_json::to_value(launcher.agent_updates(*force).await)?);
        }
        Command::InstallAgent { agent, .. } => {
            return Ok(serde_json::to_value(launcher.install_agent(*agent))?);
        }
        Command::UpdateAgent { agent, .. } => {
            return Ok(serde_json::to_value(launcher.update_agent(*agent))?);
        }
        Command::InspectAgentTasks { after, .. } => {
            return Ok(serde_json::to_value(launcher.agent_tasks(*after).await)?);
        }
        Command::AddAgentAccount { agent, name, .. } => {
            return Ok(serde_json::to_value(
                launcher
                    .add_account(*agent, name)
                    .await
                    .map_err(Error::Text)?,
            )?);
        }
        _ => {}
    }
    let provider = match command {
        Command::DiscoverConversations { provider, .. }
        | Command::ReadConversation { provider, .. }
        | Command::InspectProvider { provider, .. } => *provider,
        _ => return Err(Error::Invalid("expected provider request".to_owned())),
    };
    let root = provider::state_root(home, provider).map_err(Error::Invalid)?;
    let result = match command {
        Command::DiscoverConversations {
            provider,
            working_directory,
            cursor,
            limit,
            max_bytes,
            ..
        } => serde_json::to_value(
            provider::discover_history(
                &root,
                *provider,
                working_directory.as_deref(),
                cursor.as_deref(),
                *limit,
                *max_bytes,
            )
            .await
            .map_err(Error::Invalid)?,
        )?,
        Command::ReadConversation {
            provider,
            working_directory,
            native_conversation_id,
            before_byte,
            limit,
            max_bytes,
            ..
        } => serde_json::to_value(
            provider::read(
                &root,
                *provider,
                working_directory,
                native_conversation_id,
                *before_byte,
                *limit,
                *max_bytes,
            )
            .await
            .map_err(Error::Invalid)?,
        )?,
        Command::InspectProvider {
            provider,
            working_directory,
            ..
        } => serde_json::to_value(
            provider::inspect(
                &root,
                *provider,
                working_directory.as_deref(),
                crate::agents::executable(shell, provider.executable()).await,
            )
            .await
            .map_err(Error::Invalid)?,
        )?,
        _ => return Err(Error::Invalid("expected provider request".to_owned())),
    };
    Ok(result)
}

impl Runtime {
    pub(super) fn repository_folders(&self, project_id: Option<&str>) -> Vec<String> {
        let mut terminals = self
            .local
            .values()
            .filter_map(|local| {
                Some((
                    local.entry.project_id.as_deref() != project_id,
                    local.entry.working_dir.clone()?,
                ))
            })
            .collect::<Vec<_>>();
        terminals.sort_by_key(|(other, _)| *other);
        let mut folders: Vec<String> = Vec::new();
        for folder in terminals
            .into_iter()
            .map(|(_, folder)| folder)
            .chain(self.recent.with([]))
        {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    pub(super) fn running_folders(&self) -> Vec<String> {
        let mut running = self
            .local
            .iter()
            .filter_map(|(id, local)| Some((*id, local.entry.working_dir.clone()?)))
            .collect::<Vec<_>>();
        running.sort_by_key(|(id, _)| std::cmp::Reverse(*id));
        running.into_iter().map(|(_, folder)| folder).collect()
    }

    pub(super) fn provider(&mut self, command: &Command) -> Result<()> {
        self.job_capacity()?;
        if matches!(
            command,
            Command::InstallAgent { .. } | Command::UpdateAgent { .. }
        ) {
            self.postpone_restart();
        }
        let launcher = Arc::clone(&self.launcher);
        let command = command.clone();
        if let Command::ChooseAgent { change, .. } = &command {
            launcher.choose(change);
            self.spawn(async move {
                launcher.saved().await;
                let result = serde_json::to_value(launcher.choice()).map_err(Error::from);
                Completion::Provider { command, result }
            });
        } else if let Command::InspectUsage { .. } = &command {
            let reported = self.plans_shown();
            self.spawn(async move {
                let result = launcher
                    .usage(&reported)
                    .await
                    .map_err(Error::Invalid)
                    .and_then(|usage| serde_json::to_value(usage).map_err(Error::from));
                Completion::Provider { command, result }
            });
        } else {
            let home = self.config.home.clone();
            let shell = shell(&self.config);
            self.spawn(async move {
                let result = provider_reply(&home, &shell, &launcher, &command).await;
                Completion::Provider { command, result }
            });
        }
        Ok(())
    }

    fn plans_shown(&self) -> Vec<crate::agents::PlanReading> {
        let mut plans = Vec::new();
        for local in self.local.values() {
            let chat = &local.terminal.chat;
            if local.entry.program.as_deref() == Some(crate::agents::Agent::Antigravity.name()) {
                plans.extend(chat.app_plan());
            }
            plans.extend(
                chat.linked()
                    .borrow()
                    .as_ref()
                    .and_then(|agent| agent.plan.as_ref().map(|plan| plan.reading())),
            );
        }
        plans
    }
}
