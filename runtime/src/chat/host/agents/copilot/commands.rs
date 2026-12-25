//! The commands of Copilot.

use serde_json::Value;

use crate::chat::{
    facts::{ChatCommand, ChatControl},
    host::{
        command::{native_commands, offered},
        json::list,
    },
};

/// The commands that Copilot does not tell its extensions of, with its own words for them, by its help of
/// 1.0.130.
pub(super) const OWN: &str = "\
compact: Summarize conversation history to reduce context window usage
plan: Create an implementation plan before coding
clear: Abandon this session and start fresh
new: Start a new conversation";

/// Those that only its terminal has.
const IN_TERMINAL: &str = "\
agent: Browse and select agents
ahp: Manage the hosts your sessions run on, and the sessions on them
app: Try out the GitHub Copilot desktop app
ask: Ask a side question or reopen a recently cached answer without adding to history
changelog: Display changelog for CLI versions
collect-debug-logs: Collect debug logs to a local .tgz file
config: Open the configuration screen, or one area of it
copy: Copy the last response to the clipboard as markdown
delegate: Send this session to GitHub and Copilot will create a PR
diagnose: Analyze session logs, including why a permission request needed approval
diff: Review the changes made in the current directory
environments: Open the Environments screen to manage incoming and outgoing connections
exit: Exit the CLI
experimental: Show available experimental features
feedback: Report a bug or feature request as a public issue, or send private feedback
fork: Fork the current session into a new session and switch to it
help: Show help for interactive commands
ide: Connect to an IDE workspace
instructions: View and toggle custom instruction files
keep-alive: Prevent sleep this run
limits: View or edit session limits
login: Log in to Copilot
logout: Sign out of an account and delete its saved credentials
lsp: Manage language server configuration
move: Move your uncommitted changes into a new git worktree and switch into it
pr: Operate on pull requests for the current branch
refine: Rewrite a rough, stream-of-consciousness prompt into a clear one for review
restart: Restart the CLI, restoring supported live sessions in this process
resume: Switch sessions by ID, name, or shared session link
rewind: Pick an earlier turn to rewind to
search: Search the conversation timeline
settings: Open the settings UI, show, set, or unset a single value
statusline: Configure status line items
subagents: Configure each subagent's model and settings, or turn it on or off
tasks: View subagents, background shells, and workflow runs
terminal-setup: Configure terminal for multiline input support (shift+enter)
theme: Open the color mode picker
update: Update the CLI to the latest version
user: Manage signed-in accounts
version: Display version information and check for updates
vim: Toggle Vim mode for the input
voice: Manage voice mode
worktree: Create a new git worktree and switch into it, leaving your uncommitted changes behind";

/// Its list names these too, but its terminal does not know them.
const UNKNOWN: [&str; 3] = ["blame", "escalate", "subconscious"];

/// They widen what Copilot may do, so it takes them only from the person at its terminal.
pub(super) const OF_THE_PERSON: [&str; 4] = ["add-dir", "allow-all", "remove-dir", "yolo"];

pub(super) fn commands(event: &Value) -> impl Iterator<Item = ChatCommand> {
    let in_terminal = native_commands(IN_TERMINAL).map(|command| ChatCommand {
        terminal: true,
        ..command
    });
    let offered = list(event, "commands").filter_map(|command| {
        let mut command = offered(command).filter(|command| !UNKNOWN.contains(&&*command.name))?;
        if command.name == "allow-all" {
            command.opens = Some(ChatControl::Model);
        }
        command.terminal = command.opens.is_none() && OF_THE_PERSON.contains(&&*command.name);
        Some(command)
    });
    offered.chain(native_commands(OWN)).chain(in_terminal)
}
