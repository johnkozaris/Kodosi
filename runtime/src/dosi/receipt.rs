use serde_json::Value;

use super::{CanvasTarget, DosiTarget};
use crate::{
    deeds::{Deed, DeedTarget},
    paths,
};

const MAX_TEXT: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Receipt {
    pub action: Deed,
    pub target: Option<DosiTarget>,
    pub text: Option<String>,
}

pub(crate) enum Shown {
    Receipt(Receipt),
    Hidden,
}

pub(super) fn of(name: &str, input: &Value) -> Shown {
    use Deed as Action;
    use DeedTarget as Kind;
    let field = |key: &str| input[key].as_str().map(str::to_owned);
    let path = || field("file_path").or_else(|| field("path"));
    let mut text = None;
    let (action, kind, value) = match name {
        "Bash" | "shell" | "bash" | "powershell" => match field("command") {
            Some(command) => return command_receipt(&command, field("description")),
            None => (Action::Run, Kind::Command, None),
        },
        "Read" | "view" => (Action::Read, Kind::File, path()),
        "Write" | "create" => (Action::Write, Kind::File, path()),
        "Edit" | "MultiEdit" => (Action::Edit, Kind::File, field("file_path")),
        "NotebookEdit" => (Action::Edit, Kind::File, field("notebook_path")),
        "edit" => {
            let changed = input["changes"][0]["path"].as_str().map(str::to_owned);
            (Action::Edit, Kind::File, changed.or_else(path))
        }
        "apply_patch" => {
            let patch = input.as_str().unwrap_or_default();
            let action = if patch.contains("*** Add File:") {
                Action::Write
            } else {
                Action::Edit
            };
            let headers = ["*** Update File: ", "*** Add File: ", "*** Delete File: "];
            let file = |line: &str| {
                let mut headers = headers.iter();
                headers.find_map(|header| line.strip_prefix(header).map(str::to_owned))
            };
            let path = patch.lines().find_map(file);
            let path = path.map(|path| path.trim().to_owned());
            (action, Kind::File, path.filter(|path| !path.is_empty()))
        }
        "Glob" | "Grep" | "glob" | "grep" | "rg" => (Action::Look, Kind::Query, field("pattern")),
        "WebSearch" | "web_search" => (Action::Search, Kind::Query, field("query")),
        "WebFetch" | "web_fetch" => (Action::Fetch, Kind::Url, field("url")),
        "Task" | "Agent" | "task" => {
            text = field("description");
            let agent = field("subagent_type").or_else(|| field("agent_type"));
            (Action::Delegate, Kind::Agent, agent)
        }
        "TodoWrite" | "plan" => (Action::Plan, Kind::Tool, None),
        other => (Action::Other, Kind::Tool, Some(tool_name(other))),
    };
    Shown::Receipt(Receipt {
        action,
        target: value.map(|value| target(kind, &value)),
        text: text.map(|text| short(&text)),
    })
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

fn target(kind: DeedTarget, value: &str) -> DosiTarget {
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

pub(super) fn command_receipt(command: &str, description: Option<String>) -> Shown {
    let words = words(command);
    let start = words
        .iter()
        .position(|word| matches!(paths::name(word), "kodosi" | "kodosi.exe"));
    if let Some(start) = start
        && words[..start].iter().all(|word| is_assignment(word))
        && let Some(shown) = crate::cli::receipt::of(&words[start + 1..])
    {
        return shown;
    }
    Shown::Receipt(Receipt {
        action: Deed::Run,
        target: Some(target(DeedTarget::Command, command.trim())),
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
    action: Deed,
    kind: DeedTarget,
    value: Option<&str>,
    text: Option<String>,
) -> Shown {
    Shown::Receipt(Receipt {
        action,
        target: Some(target(kind, value.unwrap_or_default())),
        text: text.map(|text| short(&text)),
    })
}

/// Something that stands on Dosi's canvas under this key.
pub(crate) fn on_canvas(kind: DeedTarget, value: &str, key: &str) -> Receipt {
    let mut target = target(kind, value);
    target.canvas = Some(CanvasTarget {
        key: key.to_owned(),
        device: None,
    });
    Receipt {
        action: Deed::Show,
        target: Some(target),
        text: None,
    }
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
                && matches!(paths::name(shell), "sh" | "bash" | "zsh" | "fish") =>
        {
            inner.clone()
        }
        _ => command.to_owned(),
    }
}
