//! The commands of Codex: which there are, and what each does.

use serde_json::{Value, json};

use super::{Codex, facts::changed_settings, messages::refusal};
use crate::chat::{
    facts::{ChatCommand, ChatControl},
    host::{
        MOST_COMMANDS, MOST_TARGET,
        agents::bodies::answer,
        command::{native_command, native_commands, slash},
        json::{list, text, words},
        state::Chat,
    },
    items::ChatGiven,
};

/// The commands of Codex with its own words for them, by its list of 0.180.0. Its server tells of none.
const COMMANDS: &str = "\
compact: summarize conversation to prevent hitting the context limit
plan: switch to Plan mode
skills: use skills to improve how Codex performs specific tasks";

/// Those that open the menu of the model.
const SETTINGS: &str = "\
fast: 1.5x speed, increased usage
model: choose what model and reasoning effort to use
permissions: choose what Codex is allowed to do";

/// Those that only its terminal has.
const IN_TERMINAL: &str = "\
agents: open the agent command center
app: continue this session in the Desktop app
approve: approve one retry of a recent auto-review denial
archive: archive this session
cd: change the current working directory
clear: clear the terminal and start a new chat
config: configure Codex preferences
copy: copy the last response or part of it
daemon: manage the local background server
daybreak: turn Daybreak on or off
delete: permanently delete this session
diff: show git diff (including untracked files)
exit: exit Codex
experimental: toggle experimental features
export: export the conversation as markdown
feedback: send logs to maintainers or save a ZIP
fork: fork the current chat
hooks: view and manage lifecycle hooks
ide: include current selection, open files, and other context from your IDE
import: import setup, this project, and recent chats from Claude Code
init: create an AGENTS.md file with instructions for Codex
keymap: remap TUI shortcuts
logout: log out of Codex
mcp: list MCP tools
memories: configure memory use and generation
mention: mention a file
new: start a new chat during a conversation
persistent: enable persistent mode
pets: choose or hide the terminal pet
plugins: browse plugins
presets: run or save reusable prompts and slash commands
ps: list background terminals
pwd: show the current working directory
raw: toggle raw scrollback mode for copy-friendly terminal selection
rc: manage remote control for the local background server
recap: summarize the current conversation now
resume: resume a saved chat
side: start a side conversation
status: show current session configuration and token usage
statusline: configure which items appear in the status line
stop: stop all background terminals
subagents: switch between this session's subagents
theme: choose a syntax highlighting theme
title: configure which items appear in the terminal title
tui: choose the TUI mode for the next launch
vim: toggle Vim mode for the composer
voice: start or stop voice
warnings: view retained warnings and diagnostic details";

pub(super) fn offer_commands(chat: &mut Chat) {
    let review = ChatCommand {
        hint: "[--uncommitted | --base main | --commit <sha>]".to_owned(),
        ..native_command(("review", "review my current changes and find issues"))
    };
    let settings = native_commands(SETTINGS).map(|command| ChatCommand {
        opens: Some(ChatControl::Model),
        ..command
    });
    let in_terminal = native_commands(IN_TERMINAL).map(|command| ChatCommand {
        terminal: true,
        ..command
    });
    let rename = ChatCommand {
        hint: "<name>".to_owned(),
        ..native_command(("rename", "rename the current thread"))
    };
    let goal = ChatCommand {
        hint: "[<objective> | clear | pause | resume]".to_owned(),
        ..native_command(("goal", "set or view the goal for a long-running task"))
    };
    let usage = ChatCommand {
        opens: Some(ChatControl::Usage),
        ..native_command(("usage", "view ChatGPT account analytics"))
    };
    let own = native_commands(COMMANDS).chain([goal, rename, review, usage]);
    chat.set_commands(own.chain(settings).chain(in_terminal));
}

pub(super) enum Input<'a> {
    Message,
    Plan(&'a str),
    Goal(&'a str),
    Settings(Value),
    Call(&'static str, Value),
    Terminal,
}

impl<'a> Input<'a> {
    pub(super) fn parse(line: &'a str, literal: bool) -> Result<Self, crate::text::Text> {
        let Some((name, args)) = slash(line).filter(|_| !literal) else {
            return Ok(Self::Message);
        };
        Ok(match (name, args) {
            ("plan", words) => Self::Plan(words),
            ("compact", "") => Self::Call("thread/compact/start", json!({})),
            ("compact", _) => return Err(text!("Codex /compact takes no arguments.")),
            ("rename", title) if !title.is_empty() && !title.contains(char::is_control) => {
                Self::Call("thread/name/set", json!({"name": title}))
            }
            ("review", words) => {
                let mut args = words.split_whitespace();
                let target = match (args.next(), args.next(), args.next()) {
                    (None | Some("--uncommitted"), None, _) => json!({"type":"uncommittedChanges"}),
                    (Some("--base"), Some(branch), None) => {
                        json!({"type":"baseBranch","branch":branch})
                    }
                    (Some("--commit"), Some(sha), None) => json!({"type":"commit","sha":sha}),
                    _ if words.starts_with('-') => return Ok(Self::Terminal),
                    _ => json!({"type":"custom","instructions":words}),
                };
                Self::Call(
                    "review/start",
                    json!({"delivery":"inline", "target":target}),
                )
            }
            ("goal", words) => match words.to_ascii_lowercase().as_str() {
                "" => Self::Call("thread/goal/get", json!({})),
                "clear" => Self::Call("thread/goal/clear", json!({"origin":"user"})),
                "pause" => {
                    let params = json!({"origin":"user", "status":"paused"});
                    Self::Call("thread/goal/set", params)
                }
                "edit" => Self::Terminal,
                _ => Self::Goal(words),
            },
            ("model", words) if !words.is_empty() => {
                changed_settings(line).map_or(Self::Terminal, Self::Settings)
            }
            ("skills", "") => Self::Call("skills/list", json!({})),
            _ if name.bytes().all(|letter| {
                letter.is_ascii_lowercase()
                    || letter.is_ascii_digit()
                    || matches!(letter, b'-' | b'_')
            }) =>
            {
                Self::Terminal
            }
            _ => Self::Message,
        })
    }
}

impl Codex {
    /// `false` when only the terminal can run this command now.
    pub(super) fn run(
        &mut self,
        chat: &mut Chat,
        thread: &str,
        queued: &str,
        method: &'static str,
        params: &Value,
    ) -> bool {
        let mut params = params.clone();
        if method == "skills/list" {
            let folder = chat.facts().folder.as_deref();
            let Some(folder) = folder.filter(|folder| folder.len() < MOST_TARGET) else {
                return false;
            };
            params["cwds"] = json!([folder]);
        } else {
            params["threadId"] = json!(thread);
        }
        chat.queue.goes_out(queued);
        chat.give(queued, ChatGiven::Turn);
        self.call(queued.to_owned(), method, params);
        true
    }

    fn call(&mut self, queued: String, method: &'static str, params: Value) {
        self.calls
            .ask(method, params, move |codex, chat, at, reply| {
                codex.ran(chat, &queued, method, at, reply);
            });
    }

    /// Codex starts to work on a new goal at once, and on a paused one that somebody resumes. With goals off
    /// its server keeps the goal, and nobody works on it.
    pub(super) fn begin(&mut self, chat: &mut Chat, thread: &str, queued: &str, goal: &str) {
        chat.queue.goes_out(queued);
        chat.give(queued, ChatGiven::Turn);
        let params = json!({"threadId":thread, "names":["goals"]});
        let mut active = json!({"threadId":thread, "origin":"user", "status":"active"});
        let resumes = goal.eq_ignore_ascii_case("resume");
        if !resumes {
            active["objective"] = json!(goal);
        }
        let (thread, queued) = (json!(thread), queued.to_owned());
        self.calls.ask(
            "experimentalFeature/list",
            params,
            move |codex, chat, _, reply| {
                if !chat.queue.is_out(&queued) {
                    return;
                }
                let features = match reply {
                    Ok(features) => features,
                    Err(error) => return chat.queue.give_back(&queued, refusal(error)),
                };
                if list(features, "data").any(|goals| goals["enabled"] == false) {
                    let reason = text!(
                        "Codex turned goals off for this conversation. For a long task, choose the Persistent effort if the model has it."
                    );
                    return chat.queue.give_back(&queued, reason);
                }
                if resumes {
                    codex.call(queued, "thread/goal/set", active);
                } else {
                    codex.replace_goal(thread, queued, active);
                }
            },
        );
    }

    /// A goal that is not complete stays until somebody clears it.
    fn replace_goal(&mut self, thread: Value, queued: String, goal: Value) {
        let params = json!({"threadId":thread});
        self.calls
            .ask("thread/goal/get", params, move |codex, chat, _, reply| {
                if !chat.queue.is_out(&queued) {
                    return;
                }
                let before = match reply {
                    Ok(reply) => &reply["goal"],
                    Err(error) => return chat.queue.give_back(&queued, refusal(error)),
                };
                if before.is_null() {
                    return codex.call(queued, "thread/goal/set", goal);
                }
                if text(before, "status") != "complete" {
                    let reason =
                        text!("Codex already has a goal. Use /goal clear to remove it first.");
                    return chat.queue.give_back(&queued, reason);
                }
                let params = json!({"threadId":thread, "origin":"user"});
                codex
                    .calls
                    .ask("thread/goal/clear", params, move |codex, chat, _, reply| {
                        if !chat.queue.is_out(&queued) {
                            return;
                        }
                        match reply {
                            Ok(_) => codex.call(queued, "thread/goal/set", goal),
                            Err(error) => chat.queue.give_back(&queued, refusal(error)),
                        }
                    });
            });
    }

    pub(super) fn pick(&mut self, chat: &mut Chat, queued: &str, settings: Value) {
        chat.queue.goes_out(queued);
        chat.give(queued, ChatGiven::Turn);
        let queued = queued.to_owned();
        self.choose(settings, false, move |codex, chat, at, chosen| {
            if !chat.queue.is_out(&queued) {
                return;
            }
            let chosen = match chosen {
                Ok(chosen) => chosen,
                Err(error) => return chat.queue.give_back(&queued, error),
            };
            chat.ran(&queued, at);
            let chosen = ["model", "effort"].map(|key| words(&chosen, key));
            let chosen = chosen.into_iter().flatten().collect::<Vec<_>>();
            codex.command_tail = Some(if chosen.is_empty() {
                queued
            } else {
                chat.push(at, answer(&chosen.join(" · "), false))
            });
        });
    }

    /// Codex ran a command that it has a call for.
    fn ran(
        &mut self,
        chat: &mut Chat,
        queued: &str,
        method: &str,
        at: u64,
        reply: Result<&Value, &Value>,
    ) {
        if !chat.queue.is_out(queued) {
            return;
        }
        let result = match reply {
            Ok(result) => result,
            Err(error) => return chat.queue.give_back(queued, refusal(error)),
        };
        if method == "review/start" {
            chat.queue.remove(queued);
            if text(&result["turn"], "status") == "inProgress" {
                self.enter_review(text(&result["turn"], "id"));
            }
            return;
        }
        chat.ran(queued, at);
        self.command_tail = Some(queued.to_owned());
        let reply = match method {
            "thread/goal/get" | "thread/goal/set" | "thread/goal/clear" => {
                let goal = &result["goal"];
                if goal.is_null() {
                    text!("No goal is set.").to_string()
                } else {
                    format!("{}: {}", text(goal, "status"), text(goal, "objective"))
                }
            }
            "skills/list" => {
                let skills = list(result, "data")
                    .filter(|row| Some(text(row, "cwd")) == chat.facts().folder.as_deref())
                    .flat_map(|row| list(row, "skills"))
                    .filter(|skill| skill["enabled"] == true)
                    .filter_map(|skill| words(skill, "name"))
                    .filter(|name| !name.contains('`') && !name.contains(char::is_control))
                    .take(MOST_COMMANDS)
                    .map(|name| format!("`${name}`"))
                    .collect::<Vec<_>>();
                if skills.is_empty() {
                    text!("No skills available.").to_string()
                } else {
                    skills.join("\n")
                }
            }
            _ => return,
        };
        self.command_tail = Some(chat.push(at, answer(&reply, false)));
    }
}
