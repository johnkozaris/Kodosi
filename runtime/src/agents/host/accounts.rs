//! The accounts of each agent on this computer: folders beside its usual one, and those that the
//! person's shell names.

use std::{
    io::Read as _,
    path::{Component, Path, PathBuf},
};

use serde_json::Value;

use super::{shell::Facts, shell_word, start::lacks};
use crate::{
    agents::{Agent, AgentAccount, AgentPick},
    text::Text,
};

const MOST_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_HOME_ENTRIES: usize = 8_192;

/// The agents that are installed on this computer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AgentCatalog {
    here: Vec<AgentHere>,
    pub(super) finds_kodosi: bool,
}

/// An installed agent, with one account at least.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentHere {
    pub agent: Agent,
    pub accounts: Vec<AgentAccount>,
}

pub(super) fn catalog(home: &Path, facts: &Facts) -> AgentCatalog {
    let installed = Agent::ALL
        .into_iter()
        .filter(|agent| facts.has(agent.program()));
    let here = installed.map(|agent| AgentHere {
        agent,
        accounts: accounts(home, facts, agent),
    });
    AgentCatalog {
        here: here.collect(),
        finds_kodosi: facts.executable("kodosi").is_some(),
    }
}

fn accounts(home: &Path, facts: &Facts, agent: Agent) -> Vec<AgentAccount> {
    let program = agent.program();
    let Some((usual, variable)) = agent.known().home else {
        return vec![AgentAccount {
            name: program.to_owned(),
            title: title(program, program),
            command: program.to_owned(),
            identity: None,
            folder: None,
        }];
    };
    let chosen = facts
        .variable(variable)
        .and_then(|value| expand(value, home))
        .unwrap_or_else(|| home.join(usual));
    let mut others = sibling_homes(home, agent, usual);
    others.extend(
        facts
            .definitions
            .iter()
            .filter_map(|definition| referenced_home(&definition.text, home, variable))
            .filter(|path| path.is_dir())
            .map(|path| (folder_name(&path, usual, program), path)),
    );
    others.sort();
    let mut accounts = vec![account(agent, home, "default", program, &chosen)];
    let mut folders = vec![chosen];
    for (name, path) in others {
        let command = home_command(variable, &path, program);
        let Some(command) = command.filter(|_| !folders.contains(&path)) else {
            continue;
        };
        let taken = |name: &String| accounts.iter().any(|account| &account.name == name);
        let numbered = (2..).map(|number| format!("{name}-{number}"));
        let mut names = std::iter::once(name.clone()).chain(numbered);
        let name = names.find(|name| !taken(name)).unwrap_or_default();
        accounts.push(account(agent, home, &name, &command, &path));
        folders.push(path);
    }
    accounts[1..].sort_by(|left, right| left.name.cmp(&right.name));
    accounts
}

fn account(agent: Agent, home: &Path, name: &str, command: &str, folder: &Path) -> AgentAccount {
    let identity = (agent.known().identity)(home, folder).filter(|identity| {
        !identity.is_empty() && identity.len() <= 256 && !identity.chars().any(char::is_control)
    });
    AgentAccount {
        name: name.to_owned(),
        title: title(name, agent.program()),
        command: command.to_owned(),
        identity,
        folder: Some(tilde(folder, home)),
    }
}

/// What a person reads for an account: "Default" for the one the agent has by itself, else its own
/// name without the agent's name in front.
fn title(name: &str, program: &str) -> Text {
    if name == program || name == "default" {
        return text!("Default");
    }
    let own = name
        .strip_prefix(program)
        .and_then(|rest| rest.strip_prefix(['-', '_']))
        .filter(|rest| !rest.is_empty())
        .unwrap_or(name);
    let mut letters = own.chars();
    let first = letters.next().map(char::to_uppercase);
    Text::plain(
        first
            .into_iter()
            .flatten()
            .chain(letters)
            .collect::<String>(),
    )
}

impl AgentCatalog {
    pub(crate) fn agents(&self) -> impl Iterator<Item = &AgentHere> {
        self.here.iter()
    }

    pub(crate) fn get(&self, agent: Agent) -> Option<&AgentHere> {
        self.agents().find(|here| here.agent == agent)
    }
}

impl AgentHere {
    pub(crate) fn account_named(&self, name: &str) -> Result<&AgentAccount, String> {
        let mut accounts = self.accounts.iter();
        accounts
            .find(|account| account.name == name)
            .ok_or_else(|| {
                let names: Vec<_> = self.accounts.iter().map(|own| own.name.as_str()).collect();
                lacks(
                    self.agent,
                    &format!("account named {name}"),
                    "Accounts",
                    &names,
                )
            })
    }

    /// The account that the person picked last, while it is there.
    pub(super) fn usual_account(&self, pick: &AgentPick) -> Option<&AgentAccount> {
        let mut accounts = self.accounts.iter();
        let picked = accounts.find(|own| Some(&own.name) == pick.account.as_ref());
        picked.or_else(|| self.accounts.first())
    }
}

impl AgentAccount {
    pub(crate) fn folder_in(&self, home: &Path) -> Option<PathBuf> {
        let folder = self.folder.as_deref()?;
        Some(folder.strip_prefix('~').map_or_else(
            || folder.into(),
            |rest| home.join(rest.trim_start_matches(['/', '\\'])),
        ))
    }
}

/// The command that starts the agent with the account in this folder.
pub(crate) fn account_command(agent: Agent, home: &Path, folder: &Path) -> String {
    let another = agent.known().home;
    another
        .filter(|(usual, _)| folder != home.join(usual))
        .and_then(|(_, variable)| home_command(variable, folder, agent.program()))
        .unwrap_or_else(|| agent.program().to_owned())
}

pub(super) fn place(accounts: &[AgentAccount], home: &Path, folder: &Path) -> usize {
    let folder = tilde(folder, home);
    accounts
        .iter()
        .position(|account| account.folder.as_deref() == Some(folder.as_str()))
        .unwrap_or(accounts.len())
}

fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn folder_name(path: &Path, usual: &str, program: &str) -> String {
    let short = |path: &Path| {
        let name = path
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        name.strip_prefix(usual)
            .and_then(|rest| rest.strip_prefix(['-', '_']))
            .filter(|rest| !rest.is_empty())
            .unwrap_or_else(|| name.trim_start_matches('.'))
            .to_owned()
    };
    let name = short(path);
    if name.is_empty() || name == program || name == "default" {
        return path
            .parent()
            .map(short)
            .filter(|parent| !parent.is_empty())
            .unwrap_or(name);
    }
    name
}

fn home_command(variable: &str, path: &Path, program: &str) -> Option<String> {
    if cfg!(windows) {
        return None;
    }
    let assignment = shell_word(&format!("{variable}={}", path.to_str()?))?;
    Some(format!("env {assignment} {program}"))
}

fn referenced_home(text: &str, home: &Path, variable: &str) -> Option<PathBuf> {
    let assignment = format!("{variable}=");
    let found = text.match_indices(&assignment).map(|(at, key)| {
        let (before, value) = (&text[..at], &text[at + key.len()..]);
        match before.chars().next_back() {
            Some('_' | '$') => None,
            Some(letter) if letter.is_alphanumeric() => None,
            Some(quote @ ('"' | '\'')) => value.split(quote).next(),
            _ => word(value),
        }
    });
    found.flatten().find_map(|value| expand(value, home))
}

fn word(text: &str) -> Option<&str> {
    let value = match text.chars().next()? {
        quote @ ('"' | '\'') => text[1..].split(quote).next()?,
        _ => text
            .split(|c: char| c.is_whitespace() || matches!(c, ';' | ')' | '&' | '|'))
            .next()?,
    };
    (!value.is_empty()).then_some(value)
}

fn expand(value: &str, home: &Path) -> Option<PathBuf> {
    let path = if let Some(rest) = ["~/", "$HOME/", "${HOME}/"]
        .iter()
        .find_map(|prefix| value.strip_prefix(prefix))
    {
        home.join(rest)
    } else if value.starts_with('/') {
        PathBuf::from(value)
    } else {
        return None;
    };
    (!path.to_str()?.contains('$')
        && path
            .components()
            .all(|part| matches!(part, Component::RootDir | Component::Normal(_))))
    .then_some(path)
}

fn sibling_homes(home: &Path, agent: Agent, folder: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(home) else {
        return Vec::new();
    };
    entries
        .take(MAX_HOME_ENTRIES)
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let suffix = name
                .strip_prefix(folder)?
                .strip_prefix(['-', '_'])
                .filter(|suffix| {
                    !suffix.is_empty()
                        && suffix.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                        })
                })?
                .to_owned();
            let path = home.join(&name);
            (path.is_dir()
                && (is_empty(&path)
                    || agent
                        .known()
                        .account_files
                        .iter()
                        .any(|file| path.join(file).is_file())))
            .then_some((suffix, path))
        })
        .collect()
}

fn is_empty(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

/// What an agent keeps in a file of its own, such as its settings, when the file has a usual size.
pub(super) fn read_json(path: &Path) -> Option<Value> {
    crate::saver::read_json(path, MOST_FILE_BYTES).ok()
}

pub(super) fn read_text(path: &Path) -> Option<String> {
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MOST_FILE_BYTES as u64)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

pub(super) fn add(
    home: &Path,
    agent: Agent,
    name: &str,
    taken: &[String],
) -> Result<AgentAccount, Text> {
    let home_of = agent.known().home;
    let (folder, variable) = home_of
        .filter(|_| cfg!(unix))
        .ok_or_else(|| text!("Kodosi cannot add accounts for this agent."))?;
    let name = name
        .trim()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-");
    if name.is_empty()
        || name.len() > 32
        || name.starts_with('-')
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(text!("Name the account with letters, digits and hyphens."));
    }
    if taken.contains(&name) {
        return Err(text!(
            "There is already an account named {name}.",
            name = &name
        ));
    }
    let path = home.join(format!("{folder}-{name}"));
    let command = home_command(variable, &path, agent.program())
        .ok_or_else(|| text!("Kodosi cannot start an agent from this folder."))?;
    create_folder(&path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            text!("There is already an account named {name}.", name = &name)
        } else {
            text!(
                "Kodosi could not make the folder {folder}: {error}",
                folder = path.display().to_string(),
                error = Text::plain(error.to_string())
            )
        }
    })?;
    Ok(account(agent, home, &name, &command, &path))
}

#[cfg(unix)]
fn create_folder(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

#[cfg(windows)]
fn create_folder(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir(path)
}
