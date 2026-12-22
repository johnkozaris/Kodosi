//! What a phone answers to the commands that only a computer carries out.

use super::{super::Runtime, run_on_host};
use crate::{Command, Error, Result, text::Text};

pub(in crate::runtime) fn no_dosi() -> Text {
    text!("Dosi runs on the computer that hosts your sessions.")
}

impl Runtime {
    pub(super) fn on_host(&mut self, command: &Command) -> Option<Result<()>> {
        Some(Err(match command {
            Command::RestoreSessions { .. } | Command::Look { .. } => {
                self.result(command);
                return Some(Ok(()));
            }
            Command::RunInSession { .. } => match self.command_session(command) {
                Ok(_) => Error::Text(run_on_host()),
                Err(error) => error,
            },
            Command::CreateSession { .. }
            | Command::InspectAgents { .. }
            | Command::InspectAgentModels { .. }
            | Command::InspectUsage { .. }
            | Command::InspectAgentUpdates { .. }
            | Command::InstallAgent { .. }
            | Command::UpdateAgent { .. }
            | Command::InspectAgentTasks { .. }
            | Command::AddAgentAccount { .. }
            | Command::ChooseAgent { .. }
            | Command::ListFolders { .. } => {
                Error::Refused(text!("This device cannot start sessions."))
            }
            Command::Message { .. } => {
                Error::Refused(text!("This device sends no messages to agents."))
            }
            Command::BrowserStatus { .. }
            | Command::BrowserCopy { .. }
            | Command::BrowserForget { .. }
            | Command::BrowserClear { .. }
            | Command::BrowserGet { .. }
            | Command::BrowserSet { .. } => Error::Refused(text!(
                "The browsers of a computer are in the app on that computer."
            )),
            Command::ScreenStatus { .. } | Command::ScreenAllow { .. } => {
                Error::Refused(text!("Only the app on a computer shares its screen."))
            }
            Command::CanvasShow { .. }
            | Command::CanvasDesktop { .. }
            | Command::CanvasBrowse { .. }
            | Command::CanvasDocument { .. } => {
                Error::Invalid("Agents show files on the canvas of their own session.".to_owned())
            }
            Command::DiscoverConversations { .. }
            | Command::ReadConversation { .. }
            | Command::InspectProvider { .. } => Error::Refused(text!(
                "Open agent conversations on the computer that runs the agent."
            )),
            Command::ListRepositories { .. } => {
                Error::Refused(text!("Link repositories from a computer."))
            }
            Command::Sleep { .. }
            | Command::KeepAwake { .. }
            | Command::DescribeWake { .. }
            | Command::SignalWake { .. }
            | Command::RecordWakeTest { .. } => {
                Error::Invalid("A power command goes to a computer.".to_owned())
            }
            _ => return None,
        }))
    }

    pub(in crate::runtime) const fn started_by(&self, _request: &str) -> bool {
        false
    }
}
