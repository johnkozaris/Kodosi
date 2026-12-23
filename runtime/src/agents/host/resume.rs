//! The line with which an agent comes back to its conversation.

use std::path::{Path, PathBuf};

use super::{Agent, AgentSettings, Notes, Permissions, account_command, as_shell_word};

#[derive(Debug, Clone)]
pub(crate) struct AgentLine {
    pub(crate) line: String,
    /// It names a conversation. Another one lets the person choose.
    pub(crate) named: bool,
    pub(crate) quiet_settings: Option<PathBuf>,
}

pub(crate) fn attach_line(command: &str, session: &str) -> String {
    let short = session.split('-').next().unwrap_or(session);
    format!("{command} attach {short}")
}

pub(crate) fn resumed_app_line(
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
            .map(|word| as_shell_word(shell, word))
            .collect::<Vec<_>>()
            .join(" "),
    )
}

pub(crate) fn resumed_server_line(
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
            .map(|word| as_shell_word(shell, word))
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
        Some(Permissions::Ask) => vec!["--mode=".to_owned()],
        Some(Permissions::Auto) => vec!["--mode".to_owned(), "auto".to_owned()],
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

pub(crate) fn account_variable(shown: Option<String>, name: &str) -> Option<String> {
    shown.or_else(|| cfg!(windows).then(|| std::env::var(name).ok()).flatten())
}

pub(crate) fn restart_command(
    agent: Agent,
    home: &Path,
    account: &Path,
    arguments: &[String],
    changed: &AgentSettings,
    notes: &Notes,
) -> String {
    let mut words = vec![account_command(agent, home, account)];
    let through_server = agent == Agent::Codex && notes.codex_servers.is_some();
    words.extend(agent.chosen(arguments, changed, !through_server));
    agent.with_context(&words.join(" "), notes)
}

pub(crate) fn usual_line(program: &str, notes: &Notes) -> Option<String> {
    let agent = Agent::named(program)?;
    resume_line(agent, &agent.with_context(agent.program(), notes), None)
}

pub(crate) fn resume_line(
    agent: Agent,
    command: &str,
    conversation: Option<&str>,
) -> Option<String> {
    let words = resume_words(agent, conversation)?;
    Some(format!("{command} {}", words.join(" ")))
}

pub(crate) fn resume_words(agent: Agent, conversation: Option<&str>) -> Option<Vec<String>> {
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
