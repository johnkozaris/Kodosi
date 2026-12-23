//! What a session remembers of the conversation that its agent has.

use std::{path::PathBuf, time::Duration};

use tokio::time::Instant;

use crate::{
    agents::{
        Agent, AgentLine, AgentSettings, Notes, account_variable, attach_line, restart_command,
        resume_line, resumed_app_line, resumed_server_line,
    },
    terminal::TerminalSession,
};

const ENDED_GRACE: Duration = Duration::from_secs(10);

const ASK_AGAIN: Duration = Duration::from_secs(10);

const ASK_AGAIN_KNOWN: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(in crate::runtime) struct Conversation {
    /// The last line that named a conversation, also for a moment after its agent ended.
    line: Option<AgentLine>,
    listing: Option<AgentLine>,
    ended: Option<Instant>,
    asking: bool,
    asked: Option<Instant>,
}

impl Conversation {
    pub(in crate::runtime) fn ask(&mut self, now: Instant) -> bool {
        let wait = if self.line.is_some() {
            ASK_AGAIN_KNOWN
        } else {
            ASK_AGAIN
        };
        if self.asking
            || self
                .asked
                .is_some_and(|asked| now.duration_since(asked) < wait)
        {
            return false;
        }
        self.asking = true;
        self.asked = Some(now);
        true
    }

    pub(in crate::runtime) fn found(&mut self, line: Option<AgentLine>) {
        self.asking = false;
        match line {
            Some(line) if line.named => {
                self.line = Some(line);
                self.ended = None;
            }
            Some(line) => self.listing = Some(line),
            None => {}
        }
    }

    pub(in crate::runtime) fn choices_changed(&mut self) {
        self.asked = None;
    }

    pub(in crate::runtime) fn program_changed(&mut self, ended: bool, now: Instant) {
        self.asked = None;
        self.listing = None;
        if ended && self.line.is_some() {
            self.ended.get_or_insert(now);
        } else {
            self.line = None;
            self.ended = None;
        }
    }

    /// The line that brings the agent back: the one that it has now, if that names a conversation.
    pub(in crate::runtime) fn line_back(
        &self,
        fresh: Option<AgentLine>,
        now: Instant,
    ) -> Option<AgentLine> {
        let is_past = |ended| now.duration_since(ended) >= ENDED_GRACE;
        let known = self
            .line
            .as_ref()
            .filter(|_| !self.ended.is_some_and(is_past));
        match fresh {
            Some(fresh) if fresh.named => Some(fresh),
            fresh => known.cloned().or(fresh).or_else(|| self.listing.clone()),
        }
    }
}

pub(in crate::runtime) async fn agent_line(
    terminal: TerminalSession,
    program: String,
    home: PathBuf,
    notes: Notes,
    folder: Option<PathBuf>,
    changed: AgentSettings,
) -> Option<AgentLine> {
    let agent = Agent::named(&program)?;
    let Some((_, variable)) = agent.known().home else {
        return match server_line(&terminal, &notes, &changed).await {
            Some(line) => Some(line),
            None => app_line(&terminal, &notes, &changed).await,
        };
    };
    let foreground = terminal.foreground(variable).await.unwrap_or_default();
    let quiet_settings = terminal.quiet_settings().await.unwrap_or_default();
    let account = agent.account_folder(&home, account_variable(foreground.variable, variable))?;
    let attached = |session: &str| {
        Some(AgentLine {
            line: attach_line(
                &crate::agents::account_command(agent, &home, &account),
                session,
            ),
            named: true,
            quiet_settings: None,
        })
    };
    if agent == Agent::Claude
        && let [_, action, session] = foreground.arguments.as_slice()
        && action == "attach"
    {
        return attached(session);
    }
    let command = restart_command(
        agent,
        &home,
        &account,
        &foreground.arguments,
        &changed,
        &notes,
    );
    if agent == Agent::Copilot
        && let Some(folder) = &folder
    {
        super::super::creation::allow_copilot_link(account.clone(), folder.clone()).await;
    }
    let conversation = match (terminal.chat.conversation().await, foreground.group) {
        (Some(conversation), _) => Some(conversation),
        (None, Some(group)) => {
            crate::provider::shown_conversation(agent, account.clone(), group, folder.clone()).await
        }
        (None, None) => None,
    };
    if agent == Agent::Claude
        && let Some(conversation) = &conversation
        && let Some(session) =
            crate::provider::claude_background(account.clone(), folder, conversation.clone()).await
    {
        return attached(&session);
    }
    resume_line(agent, &command, conversation.as_deref()).map(|line| AgentLine {
        line,
        named: conversation.is_some(),
        quiet_settings,
    })
}

async fn app_line(
    terminal: &TerminalSession,
    notes: &Notes,
    changed: &AgentSettings,
) -> Option<AgentLine> {
    let conversation = terminal.chat.app_conversation().await?;
    let foreground = terminal
        .foreground(crate::agents::CONTEXT_VARIABLE)
        .await
        .ok()?;
    let line = resumed_app_line(&foreground.arguments, changed, &conversation, &notes.shell)?;
    Some(AgentLine {
        line,
        named: true,
        quiet_settings: None,
    })
}

async fn server_line(
    terminal: &TerminalSession,
    notes: &Notes,
    changed: &AgentSettings,
) -> Option<AgentLine> {
    let conversation = terminal.chat.conversation().await?;
    let foreground = terminal
        .foreground(crate::agents::CONTEXT_VARIABLE)
        .await
        .ok()?;
    let line = resumed_server_line(&foreground.arguments, changed, &conversation, &notes.shell)?;
    Some(AgentLine {
        line,
        named: true,
        quiet_settings: None,
    })
}
