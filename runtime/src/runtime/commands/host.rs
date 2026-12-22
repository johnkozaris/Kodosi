//! The commands that a computer carries out itself.

use std::{path::PathBuf, sync::Arc};

use super::{
    super::{
        Runtime,
        completion::Completion,
        creation::{allow_copilot_link, mount_antigravity_plugin},
    },
    run_on_host,
};
use crate::{Command, Error, Result, agents::AgentStart, protocol::WakeTest};

impl Runtime {
    pub(super) fn on_host(&mut self, command: &Command) -> Option<Result<()>> {
        Some(match command {
            Command::CreateSession { .. } => self.create(command.clone()),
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
                if self.look.change(*look) {
                    for local in self.local.values_mut() {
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

    fn list_repositories(&mut self, command: &Command, project: Option<&str>) -> Result<()> {
        self.job_capacity()?;
        let folders = self.repository_folders(project);
        let client = self.network.inner.http.client.clone();
        let command = command.clone();
        self.spawn(async move {
            let result = crate::projects::providers::choices(&client, folders)
                .await
                .map_err(Error::from);
            Completion::Repositories { command, result }
        });
        Ok(())
    }

    fn list_folders(&mut self, command: &Command, path: Option<String>) -> Result<()> {
        self.job_capacity()?;
        let home = self.config.home.clone();
        let recent = if path.is_none() {
            self.recent.with(self.running_folders())
        } else {
            Vec::new()
        };
        let command = command.clone();
        self.spawn(async move {
            let result = crate::folders::list(home, path, recent).await;
            Completion::Folders { command, result }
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
        let launcher = Arc::clone(&self.launcher);
        let antigravity_mount = self.config.manages_home().then(|| {
            (
                self.config.home.clone(),
                crate::agents::notes_folder(&self.config.data_root),
            )
        });
        let command = command.clone();
        self.spawn(async move {
            let result = async {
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
            .await;
            Completion::Terminal { command, result }
        });
        Ok(())
    }

    pub(in crate::runtime) fn started_by(&self, request: &str) -> bool {
        self.local
            .values()
            .map(|local| &local.creation)
            .chain(self.creating.values())
            .any(|command| command.request_id() == request)
    }
}
