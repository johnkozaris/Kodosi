//! The agents that a person installs on a computer. `known` says what each of them can do, the
//! `Launcher` asks them and starts them, and `running` reads and changes those that run.

mod accounts;
pub(crate) mod decisions;
mod kept;
mod known;
mod launch;
mod manage;
mod models;
mod mount;
mod plugins;
mod quiet;
mod quote;
mod resume;
mod runner;
mod running;
pub(crate) mod server;
mod shell;
mod start;
#[cfg(test)]
mod tests;
mod usage;

pub(crate) use accounts::account_command;
pub(crate) use known::{
    GroupedPlan, OwnTitle, antigravity_plan, antigravity_status, antigravity_title_command,
    claude_limits, codex_instructions, codex_limits, copilot_limits,
};
pub use launch::Launcher;
pub(crate) use mount::{mount_antigravity_plugin, unmount_antigravity_plugin};
pub(crate) use quiet::QuietHold;
pub(crate) use resume::{
    AgentLine, account_variable, attach_line, restart_command, resume_line, resume_words,
    resumed_app_line, resumed_server_line, usual_line,
};
pub(crate) use runner::{Runner, runner};
pub(crate) use running::{NO_RUNNING_AGENT, asks};
pub(crate) use shell::{executable, path_with_installed_agents};
pub(crate) use start::{Launch, RunningAgent};
pub(crate) use usage::PlanReading;
pub(crate) use {plugins::*, quote::*};

use super::*;
