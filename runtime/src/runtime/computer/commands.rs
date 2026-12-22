//! The commands that a computer carries out itself.

use std::{path::PathBuf, sync::Arc};

use serde_json::json;
use uuid::Uuid;

use super::{
    Runtime,
    creation::{allow_copilot_link, mount_antigravity_plugin},
};
use crate::{
    Command, Error, Result,
    agents::AgentStart,
    protocol::{WakeTest, parse_id},
    runtime::commands::run_on_host,
};

impl Runtime {
    pub(in crate::runtime) fn on_host(&mut self, command: &Command) -> Option<Result<()>> {
        Some(match command {
            Command::CreateSession { .. } => self.create(command.clone()),
            Command::ChangeAgent {
                session_id, change, ..
            } if self.runs_here(session_id) => self
                .command_session(command)
                .and_then(|id| self.change_agent_here(id, change))
                .map(|()| self.result(command)),
            Command::ShowChanges { session_id, .. } if self.runs_here(session_id) => self
                .command_session(command)
                .and_then(|id| {
                    self.job_capacity()?;
                    self.changes_shown(id)
                })
                .map(|shown| self.terminal_job(command, shown)),
            Command::RenameSession {
                session_id, name, ..
            } if self.is_unlisted(session_id) => self.command_session(command).map(|id| {
                self.rename_here(id, name);
                self.publish_catalog();
                self.result(command);
            }),
            Command::ListSessionDetails { after, .. } => {
                let details = self.session_details();
                let version = self.note_details(&details);
                let mut fields = json!({ "detailsVersion": version });
                if *after != Some(version) {
                    fields["details"] = json!(details);
                }
                self.result_with(command, fields);
                Ok(())
            }
            Command::RestoreSessions { .. } => {
                self.restore_saved();
                self.result(command);
                Ok(())
            }
            Command::Message {
                text,
                from_session_id,
                agent,
                ..
            } => self.send_message(command, text, from_session_id.as_deref(), agent.as_deref()),
            Command::RunInSession {
                command: line,
                agent,
                ..
            } => self.run_in_session(command, line.clone(), agent.clone()),
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => self.use_browser_settings(command),
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => self.use_screen(command),
            Command::CanvasShow { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => self.use_canvas(command),
            Command::CanvasDesktop {
                session_id,
                expected_runtime_incarnation_id: incarnation,
                caller,
                tool,
                ..
            } => self.use_desktop(command, session_id, incarnation, *caller, tool),
            Command::Look { look, .. } => {
                if self.here.look.change(*look) {
                    for local in self.here.local.values_mut() {
                        local.entry.look = *look;
                    }
                    self.publish_catalog();
                }
                self.result(command);
                Ok(())
            }
            Command::DiscoverConversations { .. }
            | Command::ReadConversation { .. }
            | Command::InspectProvider { .. }
            | Command::InspectAgents { .. }
            | Command::InspectAgentModels { .. }
            | Command::InspectUsage { .. }
            | Command::InspectAgentUpdates { .. }
            | Command::InstallAgent { .. }
            | Command::UpdateAgent { .. }
            | Command::InspectAgentTasks { .. }
            | Command::AddAgentAccount { .. }
            | Command::ChooseAgent { .. } => self.provider(command),
            Command::ListRepositories { project_id, .. } => {
                self.list_repositories(command, project_id.as_deref())
            }
            Command::ListFolders { path, .. } => self.list_folders(command, path.clone()),
            Command::Sleep { .. } => self.sleep(command),
            Command::KeepAwake { keep_awake, .. } => {
                self.keep_awake(command, *keep_awake);
                Ok(())
            }
            Command::DescribeWake { .. } => self.describe_wake(command),
            Command::SignalWake { sleeper, .. } => self.signal_wake(command, sleeper),
            Command::RecordWakeTest { hardware, woke, .. } => {
                let test = WakeTest {
                    hardware: hardware.clone(),
                    woke: *woke,
                };
                self.record_wake_test(command, test)
            }
            _ => return None,
        })
    }

    fn runs_here(&self, session: &str) -> bool {
        parse_id(session).is_ok_and(|id| self.hosts(&id))
    }

    /// Whether a session runs here that the server does not know, also not in a moment.
    fn is_unlisted(&self, session: &str) -> bool {
        parse_id(session).is_ok_and(|id| {
            self.here
                .local
                .get(&id)
                .is_some_and(|local| !local.published)
                && !self.publications.publishing.contains(&id)
        })
    }

    /// Where the pictures of a session's chat are on this computer.
    pub(in crate::runtime) fn picture_folders(&self, id: Uuid) -> Vec<PathBuf> {
        self.here.local.get(&id).map_or_else(Vec::new, |local| {
            let pictures = crate::terminal::pictures_root(&self.here.config.data_root);
            vec![local.files.1.clone(), pictures.join(id.to_string())]
        })
    }

    fn list_repositories(&mut self, command: &Command, project: Option<&str>) -> Result<()> {
        self.job_capacity()?;
        let folders = self.repository_folders(project);
        let client = self.network.inner.http.client.clone();
        let reading = async move {
            let choices = crate::projects::providers::choices(&client, folders).await;
            choices.map_err(Error::from)
        };
        self.spawn_for(command, reading, |runtime, command, repositories| {
            runtime.result_with(command, json!({ "repositories": repositories }));
            Ok(())
        });
        Ok(())
    }

    fn list_folders(&mut self, command: &Command, path: Option<String>) -> Result<()> {
        self.job_capacity()?;
        let home = self.here.config.home.clone();
        let recent = if path.is_none() {
            self.here.recent.with(self.running_folders())
        } else {
            Vec::new()
        };
        let listing = crate::folders::list(home, path, recent);
        self.spawn_for(command, listing, |runtime, command, folders| {
            runtime.result_with(command, json!({ "folders": folders }));
            Ok(())
        });
        Ok(())
    }

    fn run_in_session(
        &mut self,
        command: &Command,
        line: Option<String>,
        agent: Option<AgentStart>,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.job_capacity()?;
        let (terminal, folder, name) = self
            .here
            .local
            .get(&id)
            .map(|local| {
                (
                    local.terminal.clone(),
                    local.entry.working_dir.clone().map(PathBuf::from),
                    local.entry.name.clone(),
                )
            })
            .ok_or_else(|| Error::Text(run_on_host()))?;
        let launcher = Arc::clone(&self.here.launcher);
        let antigravity_mount = self.here.config.manages_home().then(|| {
            (
                self.here.config.home.clone(),
                crate::agents::notes_folder(&self.here.config.data_root),
            )
        });
        self.terminal_job(command, async move {
            {
                let (line, quiet_settings, opens) = match (line, agent) {
                    (Some(line), None) => (line, None, None),
                    (None, Some(agent)) => {
                        if agent.agent == crate::agents::Agent::Antigravity
                            && let Some((home, notes)) = antigravity_mount
                        {
                            mount_antigravity_plugin(home, notes).await;
                        }
                        let launch = launcher.line(&agent, &name).await.map_err(Error::Invalid)?;
                        if let (Some(home), Some(folder)) = (launch.copilot_home, folder) {
                            allow_copilot_link(home, folder).await;
                        }
                        let opens = launch.opens_in.map(crate::agents::Agent::name);
                        (launch.line, launch.quiet_settings, Some(opens))
                    }
                    _ => {
                        return Err(Error::Invalid(
                            "Run either a command or an agent.".to_owned(),
                        ));
                    }
                };
                let held = match quiet_settings.clone() {
                    Some(settings) => launcher.hold_quiet(id, settings).await,
                    None => false,
                };
                let ran = terminal.run(line).await;
                if ran.is_ok() {
                    if let Some(opens) = opens {
                        terminal.chat.opens_in(opens).await;
                    }
                } else if held && let Some(settings) = quiet_settings {
                    launcher.release_quiet_hold(id, settings).await;
                }
                ran
            }
        });
        Ok(())
    }

    pub(in crate::runtime) fn started_by(&self, request: &str) -> bool {
        self.here
            .local
            .values()
            .map(|local| &local.creation)
            .chain(self.here.creating.values())
            .any(|command| command.request_id() == request)
    }
}
