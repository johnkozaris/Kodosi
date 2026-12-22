//! What an agent says about its models when Kodosi runs it, in the form of the launcher.

use std::path::{Path, PathBuf};

use super::{Agent, AgentModel, AgentModels, AgentOption, shell::Facts, shell_word};

pub(super) const MOST_MODELS: usize = 500;

/// An agent that Kodosi asks what it has.
pub(super) struct Cli<'a> {
    pub facts: &'a Facts,
    pub home: &'a Path,
    program: Option<PathBuf>,
}

impl Cli<'_> {
    pub(super) async fn run(&self, arguments: &[&str]) -> Option<String> {
        self.facts.run(self.program.as_deref()?, arguments).await
    }
}

pub(super) async fn models(facts: &Facts, home: &Path, agent: Agent) -> AgentModels {
    let cli = Cli {
        facts,
        home,
        program: facts.executable(agent.program()),
    };
    (agent.known().models)(&cli).await
}

pub(super) fn model(
    agent: Agent,
    id: &str,
    label: &str,
    efforts: Vec<String>,
) -> Option<AgentModel> {
    let label = label.trim();
    if id.len() > 128 || label.len() > 128 || label.chars().any(char::is_control) {
        return None;
    }
    Some(AgentModel {
        id: id.to_owned(),
        label: if label.is_empty() { id } else { label }.to_owned(),
        argument: format!("{} {}", agent.known().model_flag, shell_word(id)?),
        efforts,
        contexts: Vec::new(),
    })
}

pub(super) fn options(agent: Agent, efforts: &[String]) -> Vec<AgentOption> {
    let plain = |id: &&String| {
        !id.is_empty()
            && id.len() <= 32
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    let flag = agent.known().effort_flag.into_iter();
    flag.flat_map(|(flag, start)| {
        efforts.iter().filter(plain).map(move |id| AgentOption {
            id: id.clone(),
            argument: format!("{flag} {start}{id}"),
        })
    })
    .collect()
}

/// The efforts that any of the models has, in the order of the models' own lists.
pub(super) fn every_level(models: &[AgentModel]) -> Vec<String> {
    let mut levels: Vec<String> = Vec::new();
    for AgentModel { efforts: own, .. } in models {
        for (at, level) in own.iter().enumerate() {
            if !levels.contains(level) {
                let place = |next: &String| levels.iter().position(|known| known == next);
                let before = own[at + 1..].iter().find_map(place);
                levels.insert(before.unwrap_or(levels.len()), level.clone());
            }
        }
    }
    levels
}

/// The values that a help text names after a flag: `(low, high)` or `[possible values: low, high]`.
pub(super) fn listed_values(help: &str, flag: &str) -> Vec<String> {
    let mut lines = help
        .lines()
        .skip_while(|line| !line.trim_start().starts_with(&format!("{flag} ")));
    let first = lines.next().unwrap_or_default();
    let more = lines.take_while(|line| !line.trim_start().starts_with('-'));
    let section = std::iter::once(first)
        .chain(more)
        .collect::<Vec<_>>()
        .join(" ");
    let between = |start: &str, end: char| Some(section.split_once(start)?.1.split_once(end)?.0);
    let values = between("possible values:", ']').or_else(|| between("(", ')'));
    values
        .unwrap_or_default()
        .split([',', '|'])
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}
