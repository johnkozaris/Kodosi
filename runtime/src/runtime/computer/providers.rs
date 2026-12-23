//! The agents of this computer: what is installed, their models, plans and saved conversations.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use uuid::Uuid;

use super::{Runtime, creation::shell};
use crate::{
    Command, Error, Result,
    agents::{Agent, AgentSettings, AgentTaskKind, Launcher},
    protocol::{Reply, SessionEntry, SessionStatus},
    provider,
    text::Text,
};

/// What the running agent of a session was found to be.
struct Found {
    account: Option<u8>,
    folder: Option<PathBuf>,
    outside: bool,
    note: Option<Text>,
    settings: AgentSettings,
}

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
    pub(super) fn find_account(&mut self, id: Uuid) {
        let Some(local) = self.here.local.get(&id) else {
            return;
        };
        let Some(agent) = local.entry.program.as_deref().and_then(Agent::named) else {
            return;
        };
        let terminal = local.terminal.clone();
        let launcher = Arc::clone(&self.here.launcher);
        let home = self.here.config.home.clone();
        let finding = async move {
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
            let note = if agent == Agent::Copilot {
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
            Found {
                account,
                folder,
                outside,
                note,
                settings,
            }
        };
        self.spawn(finding, move |runtime, found, _| {
            runtime.account_found(id, agent, found)
        });
    }

    fn account_found(&mut self, id: Uuid, agent: Agent, found: Found) {
        let Some(local) = self
            .here
            .local
            .get_mut(&id)
            .filter(|local| local.entry.program.as_deref() == Some(agent.name()))
        else {
            return;
        };
        let source = found
            .folder
            .clone()
            .filter(|_| agent == Agent::Copilot && !found.outside && found.account.is_some())
            .map(crate::agents::decisions::Account::Folder);
        local
            .terminal
            .canvas
            .desktop
            .copilot(&self.here.launcher, source);
        local.account_folder = found.folder;
        let settings = local.ran(agent, found.settings.changed(&local.changed));
        local.describe(|record| {
            record.account = found.account;
            if !settings.is_empty() {
                record.settings = Some(Box::new(settings));
            }
        });
        local.entry.program_outside = found.outside;
        local.entry.program_note = found.note.filter(|_| local.entry.face.is_none());
        self.hear_terminal(id);
        self.publish_catalog();
    }

    pub(super) fn tell_peers(&self, entries: &[SessionEntry]) {
        let home = kodosi_os::fs::home_dir().ok();
        let mut peers = entries
            .iter()
            .filter(|entry| !entry.hidden && entry.status == SessionStatus::Running)
            .filter_map(|entry| {
                let agent = Agent::named(entry.program.as_deref()?)?;
                let here =
                    Uuid::parse_str(&entry.id).is_ok_and(|id| self.here.local.contains_key(&id));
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
        self.here
            .links
            .reach(peers.into_iter().map(|(_, peer)| peer).collect());
    }
}

async fn provider_reply(
    home: &Path,
    shell: &Path,
    launcher: &Arc<Launcher>,
    command: &Command,
    shown: &[crate::agents::PlanReading],
) -> Result<Reply> {
    let root = |provider| provider::state_root(home, provider).map_err(Error::Invalid);
    Ok(match command {
        Command::InspectAgents { .. } => Reply::Agents {
            result: launcher.catalog().await,
        },
        Command::ChooseAgent { .. } => {
            launcher.saved().await;
            Reply::AgentChoice {
                result: launcher.choice(),
            }
        }
        Command::InspectUsage { .. } => Reply::AgentUsage {
            result: launcher.usage(shown).await,
        },
        Command::InspectAgentModels { agent, ask, .. } => Reply::AgentModels {
            result: launcher.models(*agent, *ask).await,
        },
        Command::InspectAgentUpdates { force, .. } => Reply::AgentUpdates {
            result: launcher.agent_updates(*force).await,
        },
        Command::InstallAgent { agent, .. } => Reply::AgentInstalls {
            result: launcher.change_agent(*agent, AgentTaskKind::Install),
        },
        Command::UpdateAgent { agent, .. } => Reply::AgentUpdating {
            result: launcher.change_agent(*agent, AgentTaskKind::Update),
        },
        Command::InspectAgentTasks { after, .. } => Reply::AgentTasks {
            result: launcher.agent_tasks(*after).await,
        },
        Command::AddAgentAccount { agent, name, .. } => {
            let account = launcher.add_account(*agent, name).await;
            Reply::AgentAccount {
                result: account.map_err(Error::Text)?,
            }
        }
        Command::DiscoverConversations {
            provider,
            working_directory,
            cursor,
            limit,
            max_bytes,
            ..
        } => {
            let root = root(*provider)?;
            let page = provider::discover_history(
                &root,
                *provider,
                working_directory.as_deref(),
                cursor.as_deref(),
                *limit,
                *max_bytes,
            );
            Reply::Conversations {
                result: page.await.map_err(Error::Invalid)?,
            }
        }
        Command::ReadConversation {
            provider,
            working_directory,
            native_conversation_id,
            before_byte,
            limit,
            max_bytes,
            ..
        } => {
            let root = root(*provider)?;
            let page = provider::read(
                &root,
                *provider,
                working_directory,
                native_conversation_id,
                *before_byte,
                *limit,
                *max_bytes,
            );
            Reply::Conversation {
                result: page.await.map_err(Error::Invalid)?,
            }
        }
        Command::InspectProvider {
            provider,
            working_directory,
            ..
        } => {
            let program = crate::agents::executable(shell, provider.executable()).await;
            let root = root(*provider)?;
            let info = provider::inspect(&root, *provider, working_directory.as_deref(), program);
            Reply::Provider {
                result: info.await.map_err(Error::Invalid)?,
            }
        }
        _ => return Err(Error::Invalid("expected provider request".to_owned())),
    })
}

impl Runtime {
    pub(super) fn repository_folders(&self, project_id: Option<&str>) -> Vec<String> {
        let mut terminals = self
            .here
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
            .chain(self.here.recent.with([]))
        {
            if !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    pub(super) fn running_folders(&self) -> Vec<String> {
        let mut running = self
            .here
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
        if let Command::ChooseAgent { change, .. } = command {
            self.here.launcher.choose(change);
        }
        let launcher = Arc::clone(&self.here.launcher);
        let asked = command.clone();
        let (home, shell) = (self.here.config.home.clone(), shell(&self.here.config));
        let shown = self.plans_shown();
        let reply = async move { provider_reply(&home, &shell, &launcher, &asked, &shown).await };
        self.spawn_for(command, reply, |runtime, command, reply| {
            if matches!(
                command,
                Command::InstallAgent { .. } | Command::UpdateAgent { .. }
            ) {
                runtime.follow_installs();
            }
            if let Reply::Agents { result } = &reply {
                runtime.dosi.learn(result);
            }
            runtime.reply(command, reply);
            Ok(())
        });
        Ok(())
    }

    fn plans_shown(&self) -> Vec<crate::agents::PlanReading> {
        let mut plans = Vec::new();
        for local in self.here.local.values() {
            let chat = &local.terminal.chat;
            if local.entry.program.as_deref() == Some(Agent::Antigravity.name()) {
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
