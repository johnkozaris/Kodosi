//! The chat of an agent that runs in a session here, translated from the agent's own words.

#[cfg(unix)]
mod acp;
mod agent;
mod antigravity;
mod asks;
mod calls;
mod claude;
mod codex;
mod codex_link;
mod copilot;
mod cut;
mod diff;
mod form;
mod http;
mod items;
mod link;
mod mention;
mod message;
mod pictures;
mod places;
mod queue;
pub(crate) mod relay;
mod room;
mod rows;
mod state;
#[cfg(test)]
mod tests;
mod tool;
mod viewer;

#[cfg(unix)]
pub(crate) use acp::{Choices as AcpChoices, run as run_acp};
pub(crate) use claude::{MODULE as CLAUDE_MODULE, ROWS as CLAUDE_ROWS};
pub(crate) use copilot::{
    EXTENSION as COPILOT_EXTENSION, HISTORY as COPILOT_HISTORY,
    tool_succeeded as copilot_tool_succeeded,
};
pub(crate) use link::{Links, SessionChat, report_shown};
pub(crate) use mention::Peer;
pub(crate) use room::{ChatHandle, Enter};

pub(crate) const CHAT_MODULE: &str = include_str!("../../links/chat.mjs");
pub(crate) const LINK_VARIABLE: &str = "KODOSI_AGENT_LINK";
pub(crate) const PIPE_VARIABLE: &str = "KODOSI_AGENT_PIPE";
pub(crate) const CODEX_VARIABLE: &str = "KODOSI_CODEX_SERVER";

const MOST_STEPS: usize = 1024;
const MOST_DIALOGUE: usize = 1536;
const MOST_QUEUED: usize = 16;
const MOST_CALLS: usize = 4096;
const MOST_QUESTIONS: usize = 8;
const MOST_OPTIONS: usize = 16;
const MOST_TEXT: usize = 48 * 1024;
const MOST_OUTPUT: usize = 4 * 1024;
pub(super) const MOST_TARGET: usize = 400;
const MOST_LINES: usize = 160;
const MOST_ASKS: usize = 16;
const MOST_TASKS: usize = 64;
const MOST_COMMANDS: usize = 256;
const MOST_SETTINGS: usize = 256;
const MOST_CHOICES: usize = 64;
