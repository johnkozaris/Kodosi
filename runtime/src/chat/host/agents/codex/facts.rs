//! What Codex works with: its model, its mode, its limits, and the commands that it offers.

use serde_json::{Value, json};

use super::{Codex, refused};
use crate::{
    agents::Permissions,
    chat::{
        facts::{ChatCommand, ChatContext, ChatControl, ChatMode},
        host::{
            command::{native_command, slash},
            json::{text, words},
            state::Chat,
        },
    },
};

/// The commands of Codex with its own words for them, by its list of 0.180.0. Its server tells of none.
const COMMANDS: [(&str, &str); 4] = [
    (
        "compact",
        "summarize conversation to prevent hitting the context limit",
    ),
    ("goal", "set or view the goal for a long-running task"),
    ("plan", "switch to Plan mode"),
    (
        "skills",
        "use skills to improve how Codex performs specific tasks",
    ),
];
/// Those that open the menu of the model.
const SETTINGS: [(&str, &str); 3] = [
    ("fast", "1.5x speed, increased usage"),
    ("model", "choose what model and reasoning effort to use"),
    ("permissions", "choose what Codex is allowed to do"),
];
/// Those that only its terminal has.
const IN_TERMINAL: [(&str, &str); 48] = [
    ("agents", "open the agent command center"),
    ("app", "continue this session in the Desktop app"),
    (
        "approve",
        "approve one retry of a recent auto-review denial",
    ),
    ("archive", "archive this session"),
    ("cd", "change the current working directory"),
    ("clear", "clear the terminal and start a new chat"),
    ("config", "configure Codex preferences"),
    ("copy", "copy the last response or part of it"),
    ("daemon", "manage the local background server"),
    ("daybreak", "turn Daybreak on or off"),
    ("delete", "permanently delete this session"),
    ("diff", "show git diff (including untracked files)"),
    ("exit", "exit Codex"),
    ("experimental", "toggle experimental features"),
    ("export", "export the conversation as markdown"),
    ("feedback", "send logs to maintainers or save a ZIP"),
    ("fork", "fork the current chat"),
    ("hooks", "view and manage lifecycle hooks"),
    (
        "ide",
        "include current selection, open files, and other context from your IDE",
    ),
    (
        "import",
        "import setup, this project, and recent chats from Claude Code",
    ),
    (
        "init",
        "create an AGENTS.md file with instructions for Codex",
    ),
    ("keymap", "remap TUI shortcuts"),
    ("logout", "log out of Codex"),
    ("mcp", "list MCP tools"),
    ("memories", "configure memory use and generation"),
    ("mention", "mention a file"),
    ("new", "start a new chat during a conversation"),
    ("persistent", "enable persistent mode"),
    ("pets", "choose or hide the terminal pet"),
    ("plugins", "browse plugins"),
    ("presets", "run or save reusable prompts and slash commands"),
    ("ps", "list background terminals"),
    ("pwd", "show the current working directory"),
    (
        "raw",
        "toggle raw scrollback mode for copy-friendly terminal selection",
    ),
    (
        "rc",
        "manage remote control for the local background server",
    ),
    ("recap", "summarize the current conversation now"),
    ("resume", "resume a saved chat"),
    ("side", "start a side conversation"),
    (
        "status",
        "show current session configuration and token usage",
    ),
    (
        "statusline",
        "configure which items appear in the status line",
    ),
    ("stop", "stop all background terminals"),
    ("subagents", "switch between this session's subagents"),
    ("theme", "choose a syntax highlighting theme"),
    (
        "title",
        "configure which items appear in the terminal title",
    ),
    ("tui", "choose the TUI mode for the next launch"),
    ("vim", "toggle Vim mode for the composer"),
    ("voice", "start or stop voice"),
    ("warnings", "view retained warnings and diagnostic details"),
];

impl Codex {
    pub(super) fn plan_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let mask = self.plan_mode.as_ref();
        let model = mask.and_then(|mask| words(mask, "model"));
        let effort = mask.and_then(|mask| mask.get("reasoning_effort")).cloned();
        Some(mode_settings(
            "plan",
            &model.or_else(|| facts.model.clone())?,
            &effort.unwrap_or_else(|| json!(facts.effort)),
        ))
    }

    /// How Codex works when it does not plan.
    pub(super) fn default_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let known = self.default_mode.clone();
        let (model, effort) =
            known.or_else(|| Some((facts.model.clone()?, facts.effort.clone())))?;
        Some(mode_settings("default", &model, &json!(effort)))
    }

    pub(super) fn saw_settings(&mut self, settings: &Value) {
        if text(&settings["collaborationMode"], "mode") == "plan" {
            return;
        }
        if let Some(model) = words(settings, "model") {
            let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
            self.default_mode = Some((model, effort));
        }
    }

    /// A new model, effort or permission for the conversation, from the line that says it. `false` when
    /// the line says something else, or when no conversation is there yet.
    pub(super) fn change_settings(&mut self, line: &str) -> bool {
        let (Some(thread), Some(mut settings)) = (&self.thread, changed_settings(line)) else {
            return false;
        };
        // It counts for the work after a plan too.
        if let Some((model, effort)) = &mut self.default_mode {
            *model = words(&settings, "model").unwrap_or_else(|| std::mem::take(model));
            *effort = words(&settings, "effort").or_else(|| effort.take());
        }
        settings["threadId"] = json!(thread);
        let method = "thread/settings/update";
        self.calls.ask(method, settings, |_, chat, at, reply| {
            if let Err(error) = reply {
                chat.push(at, refused(error));
            }
        });
        true
    }
}

/// The settings of a line that changes how Codex works. Typed into its terminal, the line would go to
/// whatever stands there: a message that somebody left half-written, or an open question.
fn changed_settings(line: &str) -> Option<Value> {
    let (name, args) = slash(line)?;
    let mut settings = json!({});
    for word in args.split_whitespace() {
        let (key, value) = match (name, word.split_once('=')) {
            ("model", None) => ("model", word),
            ("model", Some(("--reasoning", effort))) => ("effort", effort),
            ("model", Some(("--speed", "fast"))) => ("serviceTier", "priority"),
            ("model", Some(("--speed", _))) => ("serviceTier", "default"),
            ("permissions", None) => ("permissions", word),
            ("permissions", Some(("--approval-policy", policy))) => ("approvalPolicy", policy),
            ("permissions", Some(("--reviewer", reviewer))) => ("approvalsReviewer", reviewer),
            _ => return None,
        };
        settings[key] = json!(value);
    }
    Some(settings)
}

fn mode_settings(mode: &str, model: &str, effort: &Value) -> Value {
    json!({
        "mode": mode,
        "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
    })
}

pub(super) fn describe(chat: &mut Chat, thread: &Value) {
    chat.change_facts(|facts| {
        facts.model = words(thread, "model").or_else(|| facts.model.take());
        facts.effort = words(thread, "reasoningEffort").or_else(|| facts.effort.take());
        facts.folder = words(thread, "cwd").or_else(|| facts.folder.take());
    });
}

pub(super) fn settings(chat: &mut Chat, settings: &Value) {
    let sandbox = settings
        .get("sandboxPolicy")
        .or_else(|| settings.get("sandbox"))
        .unwrap_or(&Value::Null);
    let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
    let mode = if text(&settings["collaborationMode"], "mode") == "plan" {
        Some(ChatMode::Plan)
    } else if text(settings, "approvalsReviewer") != "user"
        && !text(settings, "approvalsReviewer").is_empty()
    {
        Some(ChatMode::Auto)
    } else {
        match (text(settings, "approvalPolicy"), text(sandbox, "type")) {
            ("never", "dangerFullAccess") => Some(ChatMode::Unrestricted),
            ("never", _) => Some(ChatMode::Rules),
            (_, "readOnly") => Some(ChatMode::Ask),
            (_, "workspaceWrite") => Some(ChatMode::Edits),
            _ => None,
        }
    };
    chat.change_facts(|facts| {
        facts.model = words(settings, "model").or_else(|| facts.model.take());
        facts.effort = effort.or_else(|| facts.effort.take());
        facts.folder = words(settings, "cwd").or_else(|| facts.folder.take());
        facts.mode = mode.or(facts.mode);
    });
}

/// The permissions of this mode, as somebody chooses them for a new session.
pub(super) const fn permissions(mode: Option<ChatMode>) -> Option<Permissions> {
    match mode {
        Some(ChatMode::Ask) => Some(Permissions::Ask),
        Some(ChatMode::Auto) => Some(Permissions::Auto),
        Some(ChatMode::Unrestricted) => Some(Permissions::Unrestricted),
        _ => None,
    }
}

/// How full the context is.
pub(super) fn used(chat: &mut Chat, usage: &Value) {
    let tokens = usage.pointer("/last/totalTokens").and_then(Value::as_u64);
    let window = usage["modelContextWindow"].as_u64();
    if let Some((tokens, window)) = tokens.zip(window) {
        chat.change_facts(|facts| facts.context = Some(ChatContext::of(tokens, window)));
    }
}

pub(super) fn limits(chat: &mut Chat, result: &Value) {
    let limits = crate::agents::codex_limits(result);
    if result.get("rateLimits").is_some() || result.get("rateLimitsByLimitId").is_some() {
        chat.change_facts(|facts| facts.limits = limits);
    }
}

pub(super) fn offer_commands(chat: &mut Chat) {
    let review = ChatCommand {
        hint: "[--uncommitted | --base main | --commit <sha>]".to_owned(),
        ..native_command(("review", "review my current changes and find issues"))
    };
    let settings = SETTINGS.map(|command| ChatCommand {
        opens: Some(ChatControl::Model),
        ..native_command(command)
    });
    let in_terminal = IN_TERMINAL.map(|command| ChatCommand {
        terminal: true,
        ..native_command(command)
    });
    let rename = ChatCommand {
        hint: "<name>".to_owned(),
        ..native_command(("rename", "rename the current thread"))
    };
    let own = COMMANDS
        .into_iter()
        .map(native_command)
        .chain([rename, review]);
    chat.set_commands(own.chain(settings).chain(in_terminal));
}
