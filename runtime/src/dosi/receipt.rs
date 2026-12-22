use std::path::Path;

use serde_json::Value;

use super::{DosiAction, DosiTarget, DosiTargetKind};

const MAX_TEXT: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub action: DosiAction,
    pub target: Option<DosiTarget>,
    pub text: Option<String>,
}

pub(crate) enum Shown {
    Receipt(Receipt),
    Hidden,
}

pub(super) fn of(folder: &Path, name: &str, input: &Value) -> Shown {
    let field = |key: &str| input.get(key).and_then(Value::as_str).map(str::to_owned);
    let receipt = |action, kind, value: Option<String>, text: Option<String>| {
        Shown::Receipt(Receipt {
            action,
            target: value.map(|value| target(kind, &value)),
            text: text.map(|text| short(&text)),
        })
    };
    match name {
        "Bash" | "shell" | "bash" | "powershell" => field("command").map_or_else(
            || receipt(DosiAction::Run, DosiTargetKind::Command, None, None),
            |command| command_receipt(folder, &command, field("description")),
        ),
        "Read" | "view" => receipt(
            DosiAction::Read,
            DosiTargetKind::File,
            field("file_path").or_else(|| field("path")),
            None,
        ),
        "Write" | "create" => receipt(
            DosiAction::Write,
            DosiTargetKind::File,
            field("file_path").or_else(|| field("path")),
            None,
        ),
        "Edit" | "MultiEdit" => receipt(
            DosiAction::Edit,
            DosiTargetKind::File,
            field("file_path"),
            None,
        ),
        "NotebookEdit" => receipt(
            DosiAction::Edit,
            DosiTargetKind::File,
            field("notebook_path"),
            None,
        ),
        "edit" => receipt(
            DosiAction::Edit,
            DosiTargetKind::File,
            input
                .get("changes")
                .and_then(Value::as_array)
                .and_then(|changes| changes.first())
                .and_then(|change| change.get("path"))
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| field("path")),
            None,
        ),
        "apply_patch" => {
            let patch = input.as_str().unwrap_or_default();
            let action = if patch.contains("*** Add File:") {
                DosiAction::Write
            } else {
                DosiAction::Edit
            };
            let path = patch
                .lines()
                .find_map(|line| {
                    line.strip_prefix("*** Update File: ")
                        .or_else(|| line.strip_prefix("*** Add File: "))
                        .or_else(|| line.strip_prefix("*** Delete File: "))
                })
                .map(str::trim)
                .filter(|path| !path.is_empty())
                .map(str::to_owned);
            receipt(action, DosiTargetKind::File, path, None)
        }
        "Glob" | "Grep" | "glob" | "grep" | "rg" => receipt(
            DosiAction::Look,
            DosiTargetKind::Query,
            field("pattern"),
            None,
        ),
        "WebSearch" | "web_search" => receipt(
            DosiAction::Search,
            DosiTargetKind::Query,
            field("query"),
            None,
        ),
        "WebFetch" | "web_fetch" => {
            receipt(DosiAction::Fetch, DosiTargetKind::Url, field("url"), None)
        }
        "Task" | "Agent" | "task" => receipt(
            DosiAction::Delegate,
            DosiTargetKind::Agent,
            field("subagent_type").or_else(|| field("agent_type")),
            field("description"),
        ),
        "TodoWrite" | "plan" => receipt(DosiAction::Plan, DosiTargetKind::Tool, None, None),
        other => receipt(
            DosiAction::Other,
            DosiTargetKind::Tool,
            Some(tool_name(other)),
            None,
        ),
    }
}

fn tool_name(name: &str) -> String {
    match name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
    {
        Some((server, tool)) => format!("{server}: {tool}"),
        None => name.to_owned(),
    }
}

pub(crate) fn target(kind: DosiTargetKind, value: &str) -> DosiTarget {
    DosiTarget {
        kind,
        value: short(value),
        canvas: None,
    }
}

fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default().trim();
    if line.len() <= MAX_TEXT && !text.trim().contains('\n') {
        return line.to_owned();
    }
    format!("{}…", &line[..line.floor_char_boundary(MAX_TEXT)])
}

pub(super) fn command_receipt(folder: &Path, command: &str, description: Option<String>) -> Shown {
    let words = words(command);
    let start = words.iter().position(|word| {
        word.rsplit(['/', '\\'])
            .next()
            .is_some_and(|name| name == "kodosi" || name == "kodosi.exe")
    });
    if let Some(start) = start
        && words[..start].iter().all(|word| is_assignment(word))
        && let Some(shown) = crate::cli::receipt::of(folder, &words[start + 1..])
    {
        return shown;
    }
    Shown::Receipt(Receipt {
        action: DosiAction::Run,
        target: Some(target(DosiTargetKind::Command, command.trim())),
        text: description.map(|text| short(&text)),
    })
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

pub(crate) fn simple(
    action: DosiAction,
    kind: DosiTargetKind,
    value: Option<&str>,
    text: Option<String>,
) -> Shown {
    Shown::Receipt(Receipt {
        action,
        target: Some(target(kind, value.unwrap_or_default())),
        text: text.map(|text| short(&text)),
    })
}

pub(super) fn words(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut characters = command.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\'' => {
                started = true;
                for quoted in characters.by_ref() {
                    if quoted == '\'' {
                        break;
                    }
                    word.push(quoted);
                }
            }
            '"' => {
                started = true;
                while let Some(quoted) = characters.next() {
                    match quoted {
                        '"' => break,
                        '\\' if matches!(characters.peek(), Some('"' | '\\' | '$' | '`')) => {
                            word.extend(characters.next());
                        }
                        other => word.push(other),
                    }
                }
            }
            '\\' => {
                started = true;
                word.extend(characters.next());
            }
            ';' | '&' | '|' | '\n' => break,
            space if space.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            other => {
                started = true;
                word.push(other);
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

pub(super) fn unwrap_shell(command: &str) -> String {
    let words = words(command);
    match words.as_slice() {
        [shell, flag, inner]
            if matches!(flag.as_str(), "-c" | "-lc")
                && shell
                    .rsplit('/')
                    .next()
                    .is_some_and(|name| matches!(name, "sh" | "bash" | "zsh" | "fish")) =>
        {
            inner.clone()
        }
        _ => command.to_owned(),
    }
}
