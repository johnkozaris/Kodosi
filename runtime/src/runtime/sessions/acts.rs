//! What a person does with one session: read it, name it, change its agent, let it go on, end it.

use std::{path::PathBuf, time::Duration};

use uuid::Uuid;

use super::target::type_line;
use crate::{
    Command, Error, Result,
    network::TerminalControl,
    protocol::{Reply, parse_id},
    runtime::Runtime,
    terminal::Answer,
};

const CONVERSATION_WAIT: Duration = Duration::from_secs(10);
pub(in crate::runtime) const GO_ON: &str = "[Kodosi] Kodosi restarted and resumed this session (any background processes from before the restart have stopped). Continue your work.";

impl Runtime {
    /// The session of a command, if it still runs as the person saw it.
    pub(in crate::runtime) fn command_session(&self, command: &Command) -> Result<Uuid> {
        let (Some(id), Some(incarnation)) = (command.session_id(), command.incarnation_id()) else {
            return Err(Error::Invalid(
                "expected a command for one running session".to_owned(),
            ));
        };
        let id = parse_id(id)?;
        self.check_incarnation(id, parse_id(incarnation)?)?;
        Ok(id)
    }

    pub(in crate::runtime) fn read(
        &mut self,
        command: &Command,
        history: bool,
        conversation: bool,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let target = self.target(id)?;
        let read: Answer<String> = if conversation {
            let folders = self.here.picture_folders(id);
            let chat = self.canvas_target(id)?.open(
                Uuid::now_v7(),
                Uuid::now_v7(),
                crate::chat::CHAT_PIPE.to_owned(),
                self.shown_name(),
            );
            Box::pin(read_conversation(chat, folders))
        } else {
            target.read(history)
        };
        self.spawn_for(command, read, |runtime, command, text| {
            runtime.reply(command, Reply::Read { text });
            Ok(())
        });
        Ok(())
    }

    pub(in crate::runtime) fn change_agent(
        &mut self,
        command: &Command,
        change: &crate::agents::AgentSettings,
    ) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let change = Box::new(change.clone());
        let terminal = self.views.session(id).ok_or(Error::NotFound)?;
        let changed = terminal.tell(TerminalControl::Agent { change });
        self.terminal_job(command, changed);
        Ok(())
    }

    pub(in crate::runtime) fn rename(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.require_owner(id)?;
        self.administer(id, command.clone())
    }

    pub(in crate::runtime) fn mark_session(
        &mut self,
        command: &Command,
        key: &str,
        unread: bool,
    ) -> Result<()> {
        let id = parse_id(key)?;
        if unread {
            let looked = self.watched().contains(key);
            self.unread.marking(key, looked);
        } else {
            if self.attention.reported_marked(key) && self.remotes.is_online(id) {
                let Some(terminal) = self.views.session(id) else {
                    return self.open_for_action(id, command);
                };
                let seen = terminal.tell(TerminalControl::Seen);
                self.views.hold(id, command);
                let request = command.request_id().to_owned();
                self.attention.told(key, tokio::time::Instant::now());
                self.spawn_for_person(seen, move |runtime, result| {
                    if let Err(error) = result {
                        tracing::debug!(%error, "a session did not hear that its person read it");
                    }
                    runtime.action_finished(id, &request);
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

    pub(in crate::runtime) fn show_changes(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        self.job_capacity()?;
        let Some(terminal) = self.views.session(id) else {
            return self.open_for_action(id, command);
        };
        let asked = terminal.tell(TerminalControl::Changes);
        self.views.hold(id, command);
        self.terminal_job(command, asked);
        Ok(())
    }

    pub(in crate::runtime) fn continue_session(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        self.reachable(id)?;
        if !self.here.hosts(&id) && self.views.session(id).is_none() {
            return self.open_for_action(id, command);
        }
        self.job_capacity()?;
        let typed = type_line(&self.target(id)?, GO_ON.to_owned(), true);
        self.views.hold(id, command);
        self.terminal_job(command, typed);
        Ok(())
    }

    pub(in crate::runtime) fn end_session(&mut self, command: &Command) -> Result<()> {
        let id = self.command_session(command)?;
        let closing = matches!(command, Command::CloseSession { .. });
        if closing && !self.here.hosts(&id) && !self.remotes.is_online(id) {
            return self.administer(id, command.clone());
        }
        self.reachable(id)?;
        if !self.here.hosts(&id) && self.views.session(id).is_none() {
            return self.open_for_action(id, command);
        }
        self.job_capacity()?;
        let response = self.target(id)?.end(closing);
        self.views.hold(id, command);
        if closing {
            let key = id.to_string();
            let chat = self.session_entries().any(|entry| {
                entry.id == key
                    && self.faces.shown(self.scope.user.as_deref(), &entry)
                        == crate::terminal::TerminalFace::Chat
            });
            if chat {
                self.faces.close_chat(&key);
            }
            self.here.closing(id);
            self.publish_catalog();
        }
        self.terminal_job(command, response);
        Ok(())
    }

    pub(in crate::runtime) fn closed_and_gone(&self, command: &Command) -> bool {
        matches!(command, Command::CloseSession { .. })
            && command
                .session_id()
                .and_then(|id| Uuid::parse_str(id).ok())
                .is_some_and(|id| !self.here.hosts(&id) && !self.remotes.has(id))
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
