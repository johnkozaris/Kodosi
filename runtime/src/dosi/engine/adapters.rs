//! How Dosi starts each agent, and what it understands of what the agent says.

use std::path::Path;

use serde_json::Value;

use super::process::{Framing, Input};
use crate::agents::Agent;

mod claude;
mod codex;
mod copilot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::dosi) enum Event {
    /// The agent's own name of its conversation.
    Conversation(String),
    /// It does not have the conversation that it should continue.
    ConversationLost,
    /// The next words of a text or a thought or, when it is done, all of them. Then they can be
    /// missing if they came before.
    Words {
        block: String,
        text: String,
        thought: bool,
        done: bool,
    },
    ToolStart {
        id: String,
        name: String,
        input: Value,
    },
    ToolEnd {
        id: String,
        failed: bool,
        output: String,
    },
    /// A line that it gets at once.
    Reply(String),
    TurnEnd {
        failed: bool,
        problem: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::dosi) struct Launch {
    pub arguments: Vec<String>,
    pub framing: Framing,
    pub variables: Vec<(String, String)>,
    pub input: Input,
}

pub(in crate::dosi) struct Choice<'a> {
    pub conversation: Option<&'a str>,
    pub resume: bool,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub system_prompt: &'a str,
    pub directory: &'a Path,
}

pub(in crate::dosi) trait Adapter: Send + Sync {
    /// Starts the agent, with the message of a turn if one waits.
    fn launch(&mut self, choice: &Choice<'_>, message: Option<&str>) -> Launch;

    fn parse(&mut self, said: &Value) -> Vec<Event>;

    /// The line that hands over another message, if the agent takes one now.
    fn message(&mut self, _text: &str) -> Option<String> {
        None
    }

    /// The line that stops the turn, if the agent knows one.
    fn interrupt(&mut self) -> Option<String> {
        None
    }

    /// What went wrong, if the agent ended before it said that the turn was over.
    fn problem(&mut self) -> Option<String> {
        None
    }

    /// Whether it has yet to say that it is ready.
    fn sets_up(&self) -> bool {
        false
    }
}

pub(in crate::dosi) fn adapter(agent: Agent) -> Option<Box<dyn Adapter>> {
    match agent {
        Agent::Claude => Some(Box::new(claude::Claude::default())),
        Agent::Codex => Some(Box::new(codex::Codex::default())),
        Agent::Copilot => Some(Box::new(copilot::Copilot::default())),
        _ => None,
    }
}

/// Whether the agent takes one message, and the next one needs a new process.
pub(in crate::dosi) const fn per_turn(agent: Agent) -> bool {
    matches!(agent, Agent::Codex)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn some_text(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

fn owned(arguments: &[&str]) -> Vec<String> {
    arguments.iter().copied().map(str::to_owned).collect()
}
