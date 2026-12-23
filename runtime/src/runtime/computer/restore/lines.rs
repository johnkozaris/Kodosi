//! The command with which an agent comes back to its conversation.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::time::Instant;

use crate::{
    agents::{Agent, AgentSettings, Notes},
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

#[derive(Debug, Clone)]
pub(in crate::runtime) struct AgentLine {
    pub(in crate::runtime) line: String,
    /// It names a conversation. Another one lets the person choose.
    pub(in crate::runtime) named: bool,
    pub(in crate::runtime) quiet_settings: Option<PathBuf>,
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

pub(super) fn attach_line(command: &str, session: &str) -> String {
    let short = session.split('-').next().unwrap_or(session);
    format!("{command} attach {short}")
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

pub(in crate::runtime) fn resumed_app_line(
    arguments: &[String],
    changed: &AgentSettings,
    conversation: &str,
    shell: &Path,
) -> Option<String> {
    let (program, rest) = arguments.split_first()?;
    if Path::new(program).file_name()? != Agent::Antigravity.program() {
        return None;
    }
    let (replaced, chosen) = chosen_since(changed, false);
    let mut words = vec![program.clone()];
    words.extend(without(
        rest,
        &[
            &[
                "-r",
                "--resume",
                "--conversation",
                "-i",
                "--prompt-interactive",
            ],
            &replaced[..],
        ]
        .concat(),
        &["-c", "--continue"],
    ));
    words.extend(chosen);
    words.extend(resume_words(Agent::Antigravity, Some(conversation))?);
    Some(
        words
            .iter()
            .map(|word| crate::agents::as_shell_word(shell, word))
            .collect::<Vec<_>>()
            .join(" "),
    )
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

pub(in crate::runtime) fn resumed_server_line(
    arguments: &[String],
    changed: &AgentSettings,
    conversation: &str,
    shell: &Path,
) -> Option<String> {
    let [program, action, rest @ ..] = arguments else {
        return None;
    };
    if Path::new(program).file_name()? != "kodosi" || action != "acp" {
        return None;
    }
    let (options, server) = rest.split_at(rest.iter().position(|word| word == "--")?);
    let (replaced, chosen) = chosen_since(changed, true);
    let mut words = vec![
        program.clone(),
        action.clone(),
        "--resume".to_owned(),
        conversation.to_owned(),
    ];
    words.extend(without(
        options,
        &[&["--resume", "--prompt"], &replaced[..]].concat(),
        &[],
    ));
    words.extend(chosen);
    words.extend(server.iter().cloned());
    Some(
        words
            .iter()
            .map(|word| crate::agents::as_shell_word(shell, word))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn chosen_since(changed: &AgentSettings, server: bool) -> (Vec<&'static str>, Vec<String>) {
    let mut replaced = Vec::new();
    let mut chosen = Vec::new();
    for (flag, value) in [("--model", &changed.model), ("--effort", &changed.effort)] {
        if let Some(value) = value {
            replaced.push(flag);
            chosen.extend([flag.to_owned(), value.clone()]);
        }
    }
    let mode = match changed.permissions.filter(|_| server) {
        Some(crate::agents::Permissions::Ask) => vec!["--mode=".to_owned()],
        Some(crate::agents::Permissions::Auto) => vec!["--mode".to_owned(), "auto".to_owned()],
        _ => Vec::new(),
    };
    if !mode.is_empty() {
        replaced.push("--mode");
        chosen.extend(mode);
    }
    (replaced, chosen)
}

fn without(words: &[String], valued: &[&str], bare: &[&str]) -> Vec<String> {
    let mut kept = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if bare.contains(&word.as_str()) {
            continue;
        }
        let (flag, joined) = word
            .split_once('=')
            .map_or((word.as_str(), false), |(flag, _)| (flag, true));
        if !valued.contains(&flag) {
            kept.push(word.clone());
        } else if !joined {
            words.next();
        }
    }
    kept
}

pub(in crate::runtime) fn account_variable(shown: Option<String>, name: &str) -> Option<String> {
    shown.or_else(|| cfg!(windows).then(|| std::env::var(name).ok()).flatten())
}

pub(in crate::runtime) fn restart_command(
    agent: Agent,
    home: &Path,
    account: &Path,
    arguments: &[String],
    changed: &AgentSettings,
    notes: &Notes,
) -> String {
    let mut words = vec![crate::agents::account_command(agent, home, account)];
    let through_server = agent == Agent::Codex && notes.codex_servers.is_some();
    words.extend(agent.chosen(arguments, changed, !through_server));
    agent.with_context(&words.join(" "), notes)
}

pub(in crate::runtime) fn usual_line(program: &str, notes: &Notes) -> Option<String> {
    let agent = Agent::named(program)?;
    resume_line(agent, &agent.with_context(agent.program(), notes), None)
}

pub(in crate::runtime) fn resume_line(
    agent: Agent,
    command: &str,
    conversation: Option<&str>,
) -> Option<String> {
    let words = resume_words(agent, conversation)?;
    Some(format!("{command} {}", words.join(" ")))
}

pub(in crate::runtime) fn resume_words(
    agent: Agent,
    conversation: Option<&str>,
) -> Option<Vec<String>> {
    Some(match (agent, conversation) {
        (Agent::Claude | Agent::Antigravity, Some(id)) => {
            vec!["--resume".to_owned(), id.to_owned()]
        }
        (Agent::Copilot, Some(id)) => vec![format!("--resume={id}")],
        (Agent::Codex, Some(id)) => vec!["resume".to_owned(), id.to_owned()],
        (Agent::Claude | Agent::Copilot, None) => vec!["--resume".to_owned()],
        (Agent::Codex, None) => vec!["resume".to_owned()],
        (Agent::Cursor | Agent::Opencode, _) | (Agent::Antigravity, None) => return None,
    })
}
