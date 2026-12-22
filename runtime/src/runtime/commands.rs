//! What each command does, or where it goes.

use std::{borrow::Cow, collections::HashSet, path::PathBuf, time::Duration};

use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(feature = "host")]
use super::creation::{allow_copilot_link, mount_antigravity_plugin};
use super::{Origin, Runtime, completion::Completion, sharing};
#[cfg(feature = "host")]
use crate::protocol::SessionStatus;
use crate::{
    Command, CommandEnvelope, Error, Result,
    protocol::{AppLifecycle, PowerBusy, SessionEntry, parse_id, same_participants},
};

const CONVERSATION_WAIT: Duration = Duration::from_secs(10);
pub(super) const GO_ON: &str = "[Kodosi] Kodosi restarted and resumed this session (any background processes from before the restart have stopped). Continue your work.";

fn run_on_host() -> crate::text::Text {
    text!("Start a program on the computer that hosts this session.")
}
#[cfg(not(feature = "host"))]
pub(super) fn no_dosi() -> crate::text::Text {
    text!("Dosi runs on the computer that hosts your sessions.")
}

impl Runtime {
    pub(super) fn apply_for_consumer(
        &mut self,
        command: &Command,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        match command {
            Command::OpenRemote { session_id, .. } => {
                self.open_view(parse_id(session_id)?, command, consumer, lifetime)
            }
            Command::DocumentOpen { .. } => self.open_document(command, consumer, lifetime),
            Command::SpeechOpen { .. }
            | Command::SpeechSave { .. }
            | Command::SpeechFeed { .. } => self.speech_command(command, consumer, lifetime),
            Command::MeetingStart { .. }
            | Command::MeetingHeard { .. }
            | Command::MeetingStop { .. }
            | Command::MeetingControl { .. }
            | Command::MeetingReply { .. } => {
                #[cfg(feature = "host")]
                return self.meeting_command(command, consumer, lifetime);
                #[cfg(not(feature = "host"))]
                return Err(Error::Invalid("Meetings require the Mac app.".to_owned()));
            }
            Command::DisconnectRemote { session_id, .. } => {
                self.release_view(parse_id(session_id)?, consumer);
                self.result(command);
                Ok(())
            }
            Command::Visible {
                session_ids,
                watching,
                on_screen,
                ..
            } => {
                self.see(
                    consumer,
                    super::attention::Shown {
                        lifetime,
                        ids: session_ids.iter().cloned().collect(),
                        watching: *watching,
                        on_screen: *on_screen,
                    },
                );
                self.result(command);
                Ok(())
            }
            Command::Presence { state, .. } => {
                #[cfg(feature = "host")]
                self.dosi.check_fresh();
                self.attention.present(consumer, *state, lifetime);
                self.attend();
                self.result(command);
                Ok(())
            }
            Command::Resync { .. } => {
                for mut event in self.snapshot_events()? {
                    event.recipient = Some(consumer);
                    self.send_event(event);
                }
                self.show_approvals(consumer);
                self.result(command);
                Ok(())
            }
            _ => self.apply(command),
        }
    }

    pub(super) fn apply(&mut self, command: &Command) -> Result<()> {
        match command {
            Command::ListSessions { .. } => {
                self.publish_asked_catalog();
                self.refresh_details();
                if self.scope.user.is_some() {
                    self.job_capacity()?;
                    self.network_command(command.clone());
                } else {
                    self.result(command);
                }
            }
            #[cfg(feature = "host")]
            Command::CreateSession { .. } => self.create(command.clone())?,
            #[cfg(feature = "host")]
            Command::RestoreSessions { .. } => {
                self.restore_saved();
                self.result(command);
            }
            #[cfg(not(feature = "host"))]
            Command::RestoreSessions { .. } => self.result(command),
            Command::ListSessionDetails { after, .. } => {
                let details = self.session_details();
                let version = self.note_details(&details);
                let mut value = super::events::answer(command, Ok(()));
                value["detailsVersion"] = json!(version);
                if *after != Some(version) {
                    value["details"] = json!(details);
                }
                self.emit(value);
            }
            Command::SuggestBranch { .. } => {
                let mut value = super::events::answer(command, Ok(()));
                value["branch"] = json!(crate::names::new_branch(&self.session_names()));
                self.emit(value);
            }
            #[cfg(not(feature = "host"))]
            Command::CreateSession { .. } => {
                return Err(Error::Refused(text!("This device cannot start sessions.")));
            }
            Command::RenameSession { .. } => self.rename(command)?,
            Command::Input { .. } => self.send_input(command)?,
            Command::ChangeAgent { .. } => self.change_agent(command)?,
            Command::Paste { .. } => self.paste(command)?,
            #[cfg(feature = "host")]
            Command::Message { .. } => self.send_message(command)?,
            #[cfg(not(feature = "host"))]
            Command::Message { .. } => {
                return Err(Error::Refused(text!(
                    "This device sends no messages to agents."
                )));
            }
            Command::Read { .. } => self.read(command)?,
            Command::CanvasAsk { .. } | Command::CanvasAttach { .. } => self.ask_canvas(command)?,
            #[cfg(feature = "host")]
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => self.use_browser_settings(command)?,
            #[cfg(not(feature = "host"))]
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => {
                return Err(Error::Refused(text!(
                    "The browsers of a computer are in the app on that computer."
                )));
            }
            #[cfg(feature = "host")]
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => {
                self.use_screen(command)?;
            }
            #[cfg(not(feature = "host"))]
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => {
                return Err(Error::Refused(text!(
                    "Only the app on a computer shares its screen."
                )));
            }
            Command::DocumentSend { .. } => self.send_to_document(command)?,
            Command::DocumentClose { .. } => self.close_document(command)?,
            Command::ChatSend { .. } => self.send_to_chat(command)?,
            Command::ChatPicture { .. } => self.fetch_picture(command)?,
            Command::SaveDraft {
                session_id,
                key,
                draft,
                expected,
                ..
            } => {
                let key = self.draft_key(session_id, key)?;
                self.drafts.put(key, draft, expected.as_ref());
            }
            Command::AppendDraft {
                session_id,
                key,
                text,
                ..
            } => {
                let key = self.draft_key(session_id, key)?;
                self.drafts.append(key, text);
            }
            Command::NotesSend {
                notebook, frame, ..
            } => self.notes_send(*notebook, frame),
            #[cfg(feature = "host")]
            Command::CanvasShow { .. }
            | Command::CanvasDesktop { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => {
                self.use_canvas(command)?;
            }
            #[cfg(not(feature = "host"))]
            Command::CanvasShow { .. }
            | Command::CanvasDesktop { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => {
                return Err(Error::Invalid(
                    "Agents show files on the canvas of their own session.".to_owned(),
                ));
            }
            Command::Show { session_id, .. } => {
                if !self.listed(&parse_id(session_id)?) {
                    return Err(Error::NotFound);
                }
                self.emit(json!({"type":"session.show", "sessionId":session_id}));
                self.result(command);
            }
            Command::ShowProject { project_id, .. } => {
                self.emit(json!({"type":"project.show", "projectId":project_id}));
                self.result(command);
            }
            Command::RetryConnection { .. } => {
                self.network.retry_now();
                self.retry_views_now();
                self.dosi_retry_now();
                self.emit(self.dosi.snapshot());
                self.result(command);
            }
            Command::Lifecycle {
                state: AppLifecycle::Background,
                ..
            } => self.go_to_background(command),
            Command::Lifecycle {
                state: AppLifecycle::Foreground,
                ..
            } => {
                if let Some(pausing) = self.pausing.take() {
                    pausing.cancel();
                }
                self.network.resume();
                self.retry_views_now();
                self.dosi_retry_now();
                self.result(command);
            }
            Command::NetworkChanged { .. } => {
                self.network.network_changed();
                self.wakes.network_changed();
                self.ask_wakes();
                self.retry_views_now();
                self.dosi_retry_now();
                self.result(command);
            }
            #[cfg(feature = "host")]
            Command::Look { look, .. } => {
                if self.look.change(*look) {
                    for local in self.local.values_mut() {
                        local.entry.look = *look;
                    }
                    self.publish_catalog();
                }
                self.result(command);
            }
            #[cfg(not(feature = "host"))]
            Command::Look { .. } => self.result(command),
            command if command.is_dosi() => self.dosi_command(command)?,
            #[cfg(feature = "talk")]
            command if command.is_talk() => self.talk_command(command)?,
            #[cfg(not(feature = "talk"))]
            command if command.is_talk() => {
                return Err(Error::Invalid("this build has no talk".to_owned()));
            }
            Command::SeeProject {
                project_id,
                position,
                looking,
                ..
            } => {
                self.see_project(project_id, *position, *looking)?;
                self.result(command);
            }
            Command::MarkProject {
                project_id, unread, ..
            } => {
                if *unread {
                    self.projects.looked.remove(project_id);
                    self.projects.unread.marking(project_id, false);
                } else {
                    let latest = self.projects.latest.get(project_id).copied();
                    self.raise_seen(project_id, latest.unwrap_or_default())?;
                }
                self.job_capacity()?;
                self.network_command(command.clone());
            }
            Command::MarkSession { .. } => self.mark_session(command)?,
            Command::PickFace {
                session_id, face, ..
            } => {
                let entry = self
                    .session_entries()
                    .find(|entry| entry.id == *session_id)
                    .cloned();
                self.faces.pick(
                    self.scope.user.as_deref(),
                    session_id,
                    *face,
                    entry.as_ref(),
                );
                self.publish_catalog();
                self.result(command);
            }
            Command::ArrangeSessions { session_ids, .. } => {
                let entries = self.entries();
                self.order
                    .arrange(self.scope.user.as_deref(), session_ids, &entries);
                self.publish_catalog();
                self.result(command);
            }
            Command::CloseSession { .. } | Command::InterruptSession { .. } => {
                self.end_session(command)?;
            }
            Command::ContinueSession { .. } => self.continue_session(command)?,
            Command::ShowChanges { .. } => self.show_changes(command)?,
            #[cfg(feature = "host")]
            Command::RunInSession { .. } => self.run_in_session(command)?,
            #[cfg(not(feature = "host"))]
            Command::RunInSession { .. } => {
                self.command_session(command)?;
                return Err(Error::Text(run_on_host()));
            }
            Command::OpenRemote { .. }
            | Command::DisconnectRemote { .. }
            | Command::Visible { .. }
            | Command::Presence { .. }
            | Command::Resync { .. } => {
                return Err(Error::Invalid(
                    "remote view commands require a current client".to_owned(),
                ));
            }
            Command::ShareSession { .. }
            | Command::AttachSession { .. }
            | Command::LeaveSession { .. }
            | Command::HideSession { .. } => self.change_membership(command)?,
            #[cfg(feature = "host")]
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
            | Command::ChooseAgent { .. } => self.provider(command)?,
            #[cfg(not(feature = "host"))]
            Command::DiscoverConversations { .. }
            | Command::ReadConversation { .. }
            | Command::InspectProvider { .. } => {
                return Err(Error::Refused(text!(
                    "Open agent conversations on the computer that runs the agent."
                )));
            }
            #[cfg(not(feature = "host"))]
            Command::ListRepositories { .. } => {
                return Err(Error::Refused(text!("Link repositories from a computer.")));
            }
            #[cfg(feature = "host")]
            Command::ListRepositories { project_id, .. } => {
                self.job_capacity()?;
                let folders = self.repository_folders(project_id.as_deref());
                let client = self.network.inner.http.client.clone();
                let command = command.clone();
                self.spawn(async move {
                    let result = crate::projects::providers::choices(&client, folders)
                        .await
                        .map_err(Error::from);
                    Completion::Repositories { command, result }
                });
            }
            #[cfg(not(feature = "host"))]
            Command::InspectAgents { .. }
            | Command::InspectAgentModels { .. }
            | Command::InspectUsage { .. }
            | Command::InspectAgentUpdates { .. }
            | Command::InstallAgent { .. }
            | Command::UpdateAgent { .. }
            | Command::InspectAgentTasks { .. }
            | Command::AddAgentAccount { .. }
            | Command::ChooseAgent { .. }
            | Command::ListFolders { .. } => {
                return Err(Error::Refused(text!("This device cannot start sessions.")));
            }
            #[cfg(feature = "host")]
            Command::Sleep { .. } => self.sleep(command)?,
            #[cfg(feature = "host")]
            Command::KeepAwake { keep_awake, .. } => self.keep_awake(command, *keep_awake),
            Command::Wake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Waking)?
            }
            Command::TestWake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Testing)?
            }
            #[cfg(feature = "host")]
            Command::DescribeWake { .. } => self.describe_wake(command)?,
            #[cfg(feature = "host")]
            Command::SignalWake { sleeper, .. } => self.signal_wake(command, sleeper)?,
            #[cfg(feature = "host")]
            Command::RecordWakeTest { hardware, woke, .. } => {
                let test = crate::protocol::WakeTest {
                    hardware: hardware.clone(),
                    woke: *woke,
                };
                self.record_wake_test(command, test)?;
            }
            #[cfg(not(feature = "host"))]
            Command::Sleep { .. }
            | Command::KeepAwake { .. }
            | Command::DescribeWake { .. }
            | Command::SignalWake { .. }
            | Command::RecordWakeTest { .. } => {
                return Err(Error::Invalid(
                    "A power command goes to a computer.".to_owned(),
                ));
            }
            #[cfg(feature = "host")]
            Command::ListFolders { path, .. } => {
                self.job_capacity()?;
                let home = self.config.home.clone();
                let recent = if path.is_none() {
                    self.recent.with(self.running_folders())
                } else {
                    Vec::new()
                };
                let (command, path) = (command.clone(), path.clone());
                self.spawn(async move {
                    let result = crate::folders::list(home, path, recent).await;
                    Completion::Folders { command, result }
                });
            }
            Command::Resize { .. } | Command::Focus { .. } | Command::Blur { .. } => {
                return Err(Error::Invalid(
                    "terminal control requires a current subscription".to_owned(),
                ));
            }
            Command::Login { .. } | Command::Logout { .. } | Command::DeleteAccount { .. } => {
                self.job_capacity()?;
                if self.auth_pending {
                    return Err(Error::Busy);
                }
                self.auth_pending = true;
                self.network_command(command.clone());
            }
            _ => {
                self.job_capacity()?;
                self.network_command(command.clone());
            }
        }
        Ok(())
    }

    fn go_to_background(&mut self, command: &Command) {
        self.drafts.flush();
        self.notes.hurry();
        let pausing = CancellationToken::new();
        if let Some(earlier) = self.pausing.replace(pausing.clone()) {
            earlier.cancel();
        }
        let command = command.clone();
        self.spawn(async move {
            tokio::select! {
                () = pausing.cancelled() => {}
                () = tokio::time::sleep(BACKGROUND_GRACE) => {}
            }
            Completion::BackgroundDue { command, pausing }
        });
    }

    pub(super) fn named<'a>(&self, command: &'a Command) -> Cow<'a, Command> {
        match command {
            Command::CreateSession { name, .. } if name.is_empty() => {
                let mut named = command.clone();
                if let Command::CreateSession { name, .. } = &mut named {
                    *name = crate::names::new_session(&self.session_names());
                }
                Cow::Owned(named)
            }
            _ => Cow::Borrowed(command),
        }
    }

    fn session_names(&self) -> HashSet<&str> {
        let names = self.remotes.values().map(|entry| entry.name.as_str());
        #[cfg(feature = "host")]
        let names = names
            .chain(self.local.values().map(|local| local.entry.name.as_str()))
            .chain(self.creating.values().filter_map(|command| match command {
                Command::CreateSession { name, .. } => Some(name.as_str()),
                _ => None,
            }));
        names.collect()
    }

    fn read(&mut self, command: &Command) -> Result<()> {
        let Command::Read {
            session_id,
            expected_runtime_incarnation_id,
            history,
            conversation,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a terminal read".to_owned()));
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(expected_runtime_incarnation_id)?)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let read: std::pin::Pin<Box<dyn Future<Output = Result<String>> + Send>> = if *conversation
        {
            #[cfg(feature = "host")]
            let folders = self.local.get(&id).map_or_else(Vec::new, |local| {
                vec![
                    local.files.1.clone(),
                    crate::terminal::pictures_root(&self.config.data_root).join(id.to_string()),
                ]
            });
            #[cfg(not(feature = "host"))]
            let folders = Vec::new();
            let chat = self.canvas_target(id)?.document(
                Uuid::now_v7(),
                crate::chat::CHAT_PIPE.to_owned(),
                self.person.clone().unwrap_or_else(|| "Someone".to_owned()),
                self.scope.user.clone(),
                Uuid::now_v7(),
            );
            Box::pin(read_conversation(chat, folders))
        } else {
            target.read(*history)
        };
        let command = command.clone();
        self.spawn(async move {
            Completion::Read {
                command,
                result: read.await,
            }
        });
        Ok(())
    }

    fn change_agent(&mut self, command: &Command) -> Result<()> {
        let Command::ChangeAgent {
            session_id,
            expected_runtime_incarnation_id,
            change,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a change of the agent".to_owned()));
        };
        let id = parse_id(session_id)?;
        self.check_incarnation(id, parse_id(expected_runtime_incarnation_id)?)?;
        self.reachable(id)?;
        #[cfg(feature = "host")]
        if self.hosts(&id) {
            self.change_agent_here(id, change)?;
            self.result(command);
            return Ok(());
        }
        self.job_capacity()?;
        let change = self.target(id)?.change_agent(change.clone());
        self.terminal_job(command, change);
        Ok(())
    }

    pub(super) fn command_session(&self, command: &Command) -> Result<Uuid> {
        let (Command::RenameSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::CloseSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::InterruptSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::ContinueSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::ShowChanges {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::RunInSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::ShareSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::AttachSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::LeaveSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }
        | Command::HideSession {
            session_id: id,
            expected_runtime_incarnation_id: incarnation,
            ..
        }) = command
        else {
            return Err(Error::Invalid(
                "expected current session mutation".to_owned(),
            ));
        };
        let id = parse_id(id)?;
        self.check_incarnation(id, parse_id(incarnation)?)?;
        Ok(id)
    }

    fn rename(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.require_owner(id)?;
        #[cfg(feature = "host")]
        if self.local.get(&id).is_some_and(|local| !local.published)
            && !self.publications.publishing.contains(&id)
        {
            if let Command::RenameSession { name, .. } = command {
                self.rename_here(id, name);
            }
            self.publish_catalog();
            self.result(command);
            return Ok(());
        }
        self.administer(id, command.clone())
    }

    #[cfg(feature = "host")]
    fn run_in_session(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        let Command::RunInSession {
            command: line,
            agent,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a command to run".to_owned()));
        };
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
        let launcher = std::sync::Arc::clone(&self.launcher);
        let antigravity_mount = self.config.manages_home().then(|| {
            (
                self.config.home.clone(),
                crate::agents::notes_folder(&self.config.data_root),
            )
        });
        let (line, agent) = (line.clone(), agent.clone());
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

    pub(super) fn closed_and_gone(&self, command: &Command) -> bool {
        matches!(command, Command::CloseSession { .. })
            && command
                .session_id()
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_some_and(|id| !self.hosts(&id) && !self.listed.contains_key(&id))
    }

    fn end_session(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        let closing = matches!(command, Command::CloseSession { .. });
        if closing && !self.hosts(&id) && !self.host_online(id) {
            return self.administer(id, command.clone());
        }
        self.reachable(id)?;
        if !self.hosts(&id) && self.remote(id).is_none() {
            return self.open_for_action(id, command);
        }
        self.job_capacity()?;
        let response = self.target(id)?.end(closing);
        self.hold_action(id, command);
        if closing {
            let key = id.to_string();
            let chat = self.session_entries().any(|entry| {
                entry.id == key
                    && self.faces.shown(self.scope.user.as_deref(), entry)
                        == crate::terminal::TerminalFace::Chat
            });
            if chat {
                self.faces.close_chat(&key);
            }
            #[cfg(feature = "host")]
            if let Some(local) = self.local.get_mut(&id) {
                local.entry.status = SessionStatus::Closing;
            }
            self.publish_catalog();
        }
        self.terminal_job(command, response);
        Ok(())
    }

    fn continue_session(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        if !self.hosts(&id) && self.remote(id).is_none() {
            return self.open_for_action(id, command);
        }
        self.job_capacity()?;
        let typed = self.target(id)?.type_line(GO_ON.to_owned(), true);
        self.hold_action(id, command);
        self.terminal_job(command, typed);
        Ok(())
    }

    fn mark_session(&mut self, command: &Command) -> Result<()> {
        let Command::MarkSession {
            session_id: key,
            unread,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected a mark of a session".to_owned()));
        };
        let id = parse_id(key)?;
        if *unread {
            let looked = self.watched().contains(key);
            self.unread.marking(key, looked);
        } else {
            if self.attention.reported_marked(key) && self.host_online(id) {
                let Some(terminal) = self.remote(id) else {
                    return self.open_for_action(id, command);
                };
                let seen = terminal.control(None, crate::network::TerminalControl::Seen);
                self.hold_action(id, command);
                let request = command.request_id().to_owned();
                self.attention.told(key, tokio::time::Instant::now());
                self.spawn(async move {
                    Completion::Seen {
                        id,
                        request,
                        result: seen.await.map(|_| ()),
                    }
                });
            }
            if self.attention.look_at(key) {
                self.publish_catalog();
            }
            if self.scope.user.is_none() {
                self.result(command);
                return Ok(());
            }
        }
        self.job_capacity()?;
        self.network_command(command.clone());
        Ok(())
    }

    fn show_changes(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        #[cfg(feature = "host")]
        if self.hosts(&id) {
            let shown = self.changes_shown(id)?;
            self.terminal_job(command, shown);
            return Ok(());
        }
        if self.remote(id).is_none() {
            return self.open_for_action(id, command);
        }
        let asked = self.target(id)?.ask_changes();
        self.hold_action(id, command);
        self.terminal_job(command, asked);
        Ok(())
    }

    #[cfg_attr(
        not(feature = "host"),
        expect(
            clippy::needless_pass_by_ref_mut,
            reason = "only a computer that hosts terminals publishes them"
        )
    )]
    pub(super) fn membership_checks(&mut self, command: &Command) -> Result<Uuid> {
        let id = self.command_session(command)?;
        match command {
            Command::ShareSession {
                expected_user_ids, ..
            } => {
                if !self.hosts(&id) {
                    return Err(Error::Refused(hosted_elsewhere()));
                }
                let session = self.require_owner(id)?;
                if session.project_id.is_some() {
                    return Err(Error::Refused(shared_with_project()));
                }
                if expected_user_ids
                    .as_ref()
                    .is_some_and(|expected| !same_participants(&session.shared_with, expected))
                {
                    return Err(Error::Refused(sharing_changed()));
                }
                #[cfg(feature = "host")]
                self.require_publication(id)?;
            }
            Command::AttachSession {
                expected_project_id,
                expected_user_ids,
                ..
            } => {
                let session = self.require_owner(id)?;
                if session.project_id != *expected_project_id
                    || !same_participants(&session.shared_with, expected_user_ids)
                {
                    return Err(Error::Refused(sharing_changed()));
                }
                #[cfg(feature = "host")]
                self.require_publication(id)?;
            }
            _ => {}
        }
        Ok(id)
    }

    fn change_membership(&mut self, command: &Command) -> Result<()> {
        let id = self.membership_checks(command)?;
        match command {
            Command::LeaveSession { .. }
                if self.hosts(&id) || self.remotes.get(&id).is_some_and(|entry| entry.is_owner) =>
            {
                return Err(Error::Refused(text!("You cannot leave your own session.")));
            }
            Command::HideSession { .. } if self.hosts(&id) => {
                return Err(Error::Refused(text!("This session runs on this computer.")));
            }
            Command::HideSession { .. } if self.host_online(id) => {
                return Err(Error::Text(self.computer_is(id, true)));
            }
            _ => {}
        }
        self.administer(id, command.clone())
    }

    fn require_owner(&self, id: Uuid) -> Result<&SessionEntry> {
        self.owned_terminal(id)
            .ok_or_else(|| Error::Refused(text!("Only the owner can change this session.")))
    }

    #[cfg(feature = "host")]
    pub(super) fn started_by(&self, request: &str) -> bool {
        self.local
            .values()
            .map(|local| &local.creation)
            .chain(self.creating.values())
            .any(|command| command.request_id() == request)
    }

    #[cfg(not(feature = "host"))]
    pub(super) const fn started_by(&self, _request: &str) -> bool {
        false
    }
}

async fn read_conversation(
    chat: impl Future<Output = Result<crate::canvas::PipeEnds>>,
    folders: Vec<PathBuf>,
) -> Result<String> {
    let mut ends = chat.await?;
    let frame = tokio::time::timeout(CONVERSATION_WAIT, ends.receiver.recv())
        .await
        .map_err(|_| Error::Busy)?
        .ok_or(Error::Stopped)?;
    tokio::task::spawn_blocking(move || match serde_json::from_slice(&frame) {
        Ok(crate::chat::ChatFrame::Snapshot(chat)) => {
            crate::chat::transcript(&chat, &folders)
        }
        _ => None,
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| {
        Error::Invalid(
            "The agent in this session reports no conversation to Kodosi. Read its screen without --conversation."
                .to_owned(),
        )
    })
}

// Android cuts an app's network access five seconds after the app moves to the background.
const BACKGROUND_GRACE: Duration = Duration::from_secs(3);

pub(crate) fn hosted_elsewhere() -> crate::text::Text {
    text!("Only the computer that hosts this session can change it.")
}

pub(crate) fn shared_with_project() -> crate::text::Text {
    text!(
        "This session is shared with its project. Remove it from the project to share it with friends."
    )
}

pub(crate) fn sharing_changed() -> crate::text::Text {
    text!("The sharing of this session changed. Open sharing again before you save.")
}

impl Runtime {
    pub(super) fn command(
        &mut self,
        envelope: &CommandEnvelope,
        consumer: Uuid,
        lifetime: CancellationToken,
        origin: Origin,
    ) {
        let command = self.named(&envelope.command);
        let command = command.as_ref();
        let rejected = |error: Error| match command {
            Command::ChatSend { .. } | Command::DosiSend { .. } | Command::Paste { .. } => {
                error.before_send()
            }
            _ => error,
        };
        let answered = crate::protocol::answers(command.operation());
        if answered && let Err(error) = self.expect_answer(command, consumer, lifetime.clone()) {
            self.refuse(command, consumer, &rejected(error));
            return;
        }
        let stale = envelope.account_epoch != self.scope.epoch
            || envelope.account_user_id != self.scope.user;
        let outcome = if stale
            && !matches!(
                command,
                Command::Visible { .. }
                    | Command::Presence { .. }
                    | Command::Lifecycle { .. }
                    | Command::NetworkChanged { .. }
                    | Command::Resync { .. }
                    | Command::Look { .. }
                    | Command::NotesSend { .. }
            ) {
            Err(Error::Stale)
        } else if origin != Origin::App
            && (command.is_speech()
                || matches!(
                    command,
                    Command::TalkStart {
                        speech: Some(_),
                        ..
                    }
                ))
        {
            Err(Error::Invalid(
                "Only the app can use speech settings.".into(),
            ))
        } else if command.is_draft() && (origin != Origin::App || envelope.computer.is_some()) {
            Err(Error::Invalid(
                "Only the app can access chat drafts.".into(),
            ))
        } else if origin != Origin::App && command.desktop_owner_only() {
            Err(Error::Invalid(
                "Use the Kodosi app to control a window.".to_owned(),
            ))
        } else if origin != Origin::App && command.from_recorder() {
            Err(Error::Invalid(
                "Only the recording app can write a meeting transcript.".to_owned(),
            ))
        } else {
            let requester = sharing::Requester {
                consumer,
                lifetime,
                origin,
            };
            self.admit(command, envelope.computer.as_deref(), requester)
        };
        if let Err(error) = outcome {
            if answered {
                self.error(command, &rejected(error));
            } else {
                tracing::debug!(%error, operation = command.operation(), "a message that gets no answer went nowhere");
            }
        }
    }
}
