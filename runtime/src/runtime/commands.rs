//! What each command does, or where it goes.

use std::{borrow::Cow, collections::HashSet, path::PathBuf, time::Duration};

use serde_json::json;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Origin, Runtime, completion::Completion, sharing};
#[cfg(feature = "host")]
use crate::protocol::SessionStatus;
use crate::{
    Command, CommandEnvelope, Error, Result,
    network::TerminalControl,
    protocol::{AppLifecycle, PowerBusy, SessionEntry, parse_id, same_participants},
    terminal::Answer,
};

#[cfg(feature = "host")]
mod host;
#[cfg(not(feature = "host"))]
mod viewer;

#[cfg(not(feature = "host"))]
pub(super) use viewer::no_dosi;

const CONVERSATION_WAIT: Duration = Duration::from_secs(10);
pub(super) const GO_ON: &str = "[Kodosi] Kodosi restarted and resumed this session (any background processes from before the restart have stopped). Continue your work.";

fn run_on_host() -> crate::text::Text {
    text!("Start a program on the computer that hosts this session.")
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
            Command::DocumentOpen {
                session_id,
                pipe,
                key,
                ..
            } => {
                self.open_document(
                    parse_id(session_id)?,
                    parse_id(pipe)?,
                    key,
                    consumer,
                    lifetime,
                )?;
                self.result(command);
                self.keep_pipes();
                Ok(())
            }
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
        if let Some(done) = self.on_host(command) {
            return done;
        }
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
            Command::RenameSession { .. } => self.rename(command)?,
            Command::Input { text, enter, .. } => self.send_input(command, text, *enter)?,
            Command::ChangeAgent { change, .. } => self.change_agent(command, change)?,
            Command::Paste { .. } => self.paste(command)?,
            Command::Read {
                history,
                conversation,
                ..
            } => self.read(command, *history, *conversation)?,
            Command::CanvasAsk {
                session_id,
                request,
                ..
            } => {
                let canvas = self.canvas_to_ask(session_id, request.changes_control())?;
                self.canvas_job(command, canvas.canvas(request.clone()));
            }
            Command::CanvasAttach {
                session_id,
                path,
                page,
                ..
            } => {
                let canvas = self.canvas_to_ask(session_id, false)?;
                let attached = canvas.attach(PathBuf::from(path), *page);
                self.canvas_job(command, async move {
                    let key = attached.await?;
                    Ok(crate::canvas::CanvasAnswer::Attached { key })
                });
            }
            Command::DocumentSend {
                pipe, more, data, ..
            } => self.send_to_document(parse_id(pipe)?, *more, data)?,
            Command::DocumentClose { pipe, .. } => {
                self.pipes.remove(&parse_id(pipe)?);
            }
            Command::ChatSend { .. } => self.send_to_chat(command)?,
            Command::ChatPicture {
                pipe, name, small, ..
            } => self.fetch_picture(command, parse_id(pipe)?, name, *small)?,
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
            Command::MarkSession {
                session_id, unread, ..
            } => self.mark_session(command, session_id, *unread)?,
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
            Command::Wake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Waking)?
            }
            Command::TestWake { device_id, .. } => {
                self.start_wake(command, device_id, PowerBusy::Testing)?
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

    fn read(&mut self, command: &Command, history: bool, conversation: bool) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let read: Answer<String> = if conversation {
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
            target.read(history)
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

    fn change_agent(
        &mut self,
        command: &Command,
        change: &crate::agents::AgentSettings,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        #[cfg(feature = "host")]
        if self.hosts(&id) {
            self.change_agent_here(id, change)?;
            self.result(command);
            return Ok(());
        }
        self.job_capacity()?;
        let change = Box::new(change.clone());
        let terminal = self.remote(id).ok_or(Error::NotFound)?;
        let changed = terminal.tell(TerminalControl::Agent { change });
        self.terminal_job(command, changed);
        Ok(())
    }

    /// The session of a command, if it still runs as the person saw it.
    pub(super) fn command_session(&self, command: &Command) -> Result<Uuid> {
        let (Some(id), Some(incarnation)) = (command.session_id(), command.incarnation_id()) else {
            return Err(Error::Invalid(
                "expected a command for one running session".to_owned(),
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

    fn mark_session(&mut self, command: &Command, key: &str, unread: bool) -> Result<()> {
        let id = parse_id(key)?;
        if unread {
            let looked = self.watched().contains(key);
            self.unread.marking(key, looked);
        } else {
            if self.attention.reported_marked(key) && self.host_online(id) {
                let Some(terminal) = self.remote(id) else {
                    return self.open_for_action(id, command);
                };
                let seen = terminal.tell(TerminalControl::Seen);
                self.hold_action(id, command);
                let request = command.request_id().to_owned();
                self.attention.told(key, tokio::time::Instant::now());
                self.spawn(async move {
                    Completion::Seen {
                        id,
                        request,
                        result: seen.await,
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
        let Some(terminal) = self.remote(id) else {
            return self.open_for_action(id, command);
        };
        let asked = terminal.tell(TerminalControl::Changes);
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
