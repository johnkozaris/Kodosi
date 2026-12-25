//! What a call of Codex is, in words of the chat.

use std::path::Path;

use serde_json::Value;

use super::DELEGATION;
use crate::{
    chat::{
        host::{
            MOST_OUTPUT, MOST_TARGET, MOST_TEXT,
            agents::diff,
            cut::{ends_of, joined, start_of},
            json::{list, parts, text, words},
            mcp::{for_person, mcp, mcp_text, visible_content},
            pictures,
            places::Places,
            state::Chat,
        },
        items::{ChatBody, ChatPicture},
        steps::{ChatTool, ToolDetail, ToolKind, ToolState},
    },
    paths,
};

pub(super) fn end(tool: &mut ChatTool, item: &Value, done: bool) {
    tool.state = state_of(item, done);
    if let Some(ToolDetail::Command {
        output, background, ..
    }) = &mut tool.detail
    {
        *background = false;
        if let Some(whole) = item["aggregatedOutput"].as_str() {
            *output = ends_of(whole, MOST_OUTPUT);
        }
    }
}

pub(super) fn state_of(item: &Value, done: bool) -> ToolState {
    match text(item, "status") {
        "completed" => ToolState::Done,
        "failed" if found_nothing(item) => ToolState::Done,
        "failed" => ToolState::Failed,
        "declined" => ToolState::Denied,
        "interrupted" => ToolState::Stopped,
        "" if done && matches!(text(item, "type"), "webSearch" | "imageView") => ToolState::Done,
        _ => ToolState::Running,
    }
}

/// A search that finds nothing ends with 1 and says nothing.
fn found_nothing(item: &Value) -> bool {
    let mut actions = list(item, "commandActions").peekable();
    item["exitCode"] == 1
        && text(item, "aggregatedOutput").is_empty()
        && actions.peek().is_some()
        && actions.all(|action| text(action, "type") == "search")
}

pub(super) fn mcp_call(item: &Value) -> ToolDetail {
    let mut detail = mcp(text(item, "server"), text(item, "tool"), &item["arguments"]);
    if let ToolDetail::Mcp {
        output, error, ms, ..
    } = &mut detail
    {
        *output = joined(
            list(&item["result"], "content")
                .filter(|block| text(block, "type") == "text" && visible_content(block))
                .map(|block| mcp_text(text(block, "text"))),
            "\n",
            MOST_OUTPUT,
        );
        mcp_text(text(&item["error"], "message")).clone_into(error);
        *ms = item["durationMs"].as_u64();
    }
    detail
}

/// Where an agent cannot put a program of its own.
const SYSTEM: [&str; 8] = [
    "/bin/",
    "/etc/",
    "/nix/",
    "/opt/",
    "/run/",
    "/usr/",
    r"c:\program files\",
    r"c:\windows\",
];

/// The command as Codex shows it: without the shell that it puts around each. A shell from elsewhere
/// stays, because a person decides about it too.
pub(super) fn plain(command: &str) -> String {
    let words = shlex::split(command).unwrap_or_default();
    let [shell, flags @ .., script] = words.as_slice() else {
        return command.to_owned();
    };
    let shell = shell.to_lowercase();
    let flags = flags.iter().map(String::as_str).collect::<Vec<_>>();
    let runs = match paths::name(&shell).trim_end_matches(".exe") {
        "bash" | "sh" | "zsh" => matches!(flags.as_slice(), ["-c" | "-lc"]),
        "powershell" | "pwsh" => {
            matches!(flags.as_slice(), ["-Command"] | ["-NoProfile", "-Command"])
        }
        _ => false,
    };
    let of_the_system = !shell.contains(['/', '\\'])
        || paths::is_straight(&shell) && SYSTEM.iter().any(|folder| shell.starts_with(folder));
    if runs && of_the_system {
        script.clone()
    } else {
        command.to_owned()
    }
}

pub(super) fn command(item: &Value, places: &Places) -> ChatTool {
    let actions = list(item, "commandActions").collect::<Vec<_>>();
    // The provider can classify just the last read in a compound shell command.
    // Use those actions for the label, and the original command for inspection.
    let actual = plain(text(item, "command"));
    let summary = joined(
        actions.iter().map(|action| text(action, "command")),
        "\n",
        if actual.is_empty() {
            MOST_OUTPUT
        } else {
            MOST_TARGET
        },
    );
    let command = if actual.is_empty() { &summary } else { &actual };
    let all = |kinds: &[&str]| {
        !actions.is_empty()
            && actions
                .iter()
                .all(|action| kinds.contains(&text(action, "type")))
    };
    let (kind, target) = if all(&["read"]) {
        let names = actions
            .iter()
            .map(|action| match text(action, "path") {
                "" => text(action, "name").to_owned(),
                path => places.file(path),
            })
            .collect::<Vec<_>>()
            .join(", ");
        (ToolKind::Read, names)
    } else if all(&["search", "listFiles"]) {
        let subject = actions
            .iter()
            .find_map(|action| words(action, "query").or_else(|| words(action, "path")))
            .unwrap_or_default();
        (ToolKind::Search, subject)
    } else {
        let label = if summary.is_empty() {
            &actual
        } else {
            &summary
        };
        (ToolKind::Command, start_of(label, MOST_TARGET).to_owned())
    };
    ChatTool {
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail: Some(ToolDetail::command(command)),
        ..ChatTool::new("shell", kind, ToolState::Running)
    }
}

pub(super) fn change(item: &Value, places: &Places) -> Option<ChatTool> {
    let changes = item.get("changes")?.as_array()?;
    let changes = &changes[..changes.len().min(diff::MOST_FILES)];
    let first = changes.first()?;
    let files = changes
        .iter()
        .map(|change| {
            let given = text(change, "diff");
            let diff_change = match text(&change["kind"], "type") {
                "add" => diff::written(given),
                "delete" => diff::between(given, ""),
                _ => diff::hunks(given),
            };
            diff_change.file(text(change, "path"))
        })
        .collect::<Vec<_>>();
    let detail = diff::detail_many(files)?;
    let names = changes
        .iter()
        .map(|change| places.file(text(change, "path")))
        .collect::<Vec<_>>()
        .join(", ");
    let kind = if text(&first["kind"], "type") == "add" {
        ToolKind::Write
    } else {
        ToolKind::Edit
    };
    Some(ChatTool {
        target: start_of(&names, MOST_TARGET).to_owned(),
        detail: Some(detail),
        picture_target: pictures::target(
            changes
                .iter()
                .filter(|change| text(&change["kind"], "type") != "delete")
                .map(|change| text(change, "path")),
        ),
        ..ChatTool::new("apply_patch", kind, ToolState::Running)
    })
}

pub(super) fn plan(words: &str, done: bool) -> ChatTool {
    let state = if done {
        ToolState::Done
    } else {
        ToolState::Running
    };
    ChatTool {
        detail: Some(ToolDetail::plan(words)),
        ..ChatTool::new("plan", ToolKind::Plan, state)
    }
}

pub(super) fn show(chat: &mut Chat, at: u64, pictures: Vec<ChatPicture>, item: &Value) {
    if pictures.is_empty() {
        return;
    }
    chat.push(
        at,
        ChatBody::Pictures {
            pictures,
            text: start_of(text(item, "revisedPrompt"), MOST_TEXT).to_owned(),
        },
    );
}

pub(super) fn other(kind: &str, item: &Value, places: &Places, done: bool) -> Option<ChatTool> {
    let (shown, subject) = match kind {
        "webSearch" => (ToolKind::Web, words(item, "query")),
        DELEGATION => (ToolKind::Agent, words(item, "prompt")),
        "mcpToolCall" | "dynamicToolCall" => (ToolKind::Other, words(item, "tool")),
        "imageView" => (
            ToolKind::Read,
            words(item, "path").map(|path| places.file(&path)),
        ),
        "imageGeneration" => (ToolKind::Other, words(item, "revisedPrompt")),
        _ => return None,
    };
    Some(ChatTool {
        target: start_of(&subject.unwrap_or_default(), MOST_TARGET).to_owned(),
        picture_target: pictures::target((kind == "imageView").then(|| text(item, "path"))),
        ..ChatTool::new(kind, shown, state_of(item, done))
    })
}

pub(super) fn pictures_of(kind: &str, item: &Value) -> (Vec<ChatPicture>, Vec<ChatPicture>) {
    match kind {
        "imageView" => (pictures::of(item).into_iter().collect(), Vec::new()),
        "imageGeneration" => (Vec::new(), pictures::of(item).into_iter().collect()),
        "mcpToolCall" => {
            let shown = parts(&item["result"], "content", "image");
            let shown = shown.filter_map(|block| Some((for_person(block), pictures::of(block)?)));
            let (for_person, looked_at) = pictures::split(shown);
            (looked_at, for_person)
        }
        _ => (Vec::new(), Vec::new()),
    }
}

pub(crate) fn take_pictures(event: &mut Value, folder: &Path) {
    match event {
        Value::Object(fields) => {
            let kind = fields
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if kind == "reasoning" {
                return;
            }
            if kind == "mcpToolCall" {
                if let Some(content) = fields
                    .get_mut("result")
                    .and_then(|result| result.get_mut("content"))
                    .and_then(Value::as_array_mut)
                {
                    for block in content
                        .iter_mut()
                        .filter(|block| text(block, "type") == "image")
                    {
                        take_pictures(block, folder);
                    }
                }
                return;
            }
            let file = |key: &str| fields.get(key).and_then(Value::as_str).map(Path::new);
            let kept = match kind {
                "localImage" | "imageView" => {
                    file("path").map(|path| pictures::keep_file(path, folder))
                }
                "imageGeneration" => file("savedPath")
                    .map(|path| pictures::keep_file(path, folder))
                    .filter(|kept| !kept.name.is_empty())
                    .or_else(|| {
                        let data = fields.get("result")?.as_str()?;
                        Some(pictures::keep_bytes(data, folder))
                    }),
                "image" => fields
                    .get("data")
                    .or_else(|| {
                        fields
                            .get("url")
                            .filter(|url| url.as_str().is_some_and(|url| url.starts_with("data:")))
                    })
                    .and_then(Value::as_str)
                    .map(|data| pictures::keep_bytes(data, folder)),
                _ => {
                    for (key, inner) in fields.iter_mut() {
                        if key != pictures::KEY {
                            take_pictures(inner, folder);
                        }
                    }
                    return;
                }
            };
            if let Some(kept) = kept {
                fields.remove("result");
                fields.remove("data");
                fields.insert(pictures::KEY.to_owned(), pictures::shown(&kept));
            }
        }
        Value::Array(items) => {
            for item in items {
                take_pictures(item, folder);
            }
        }
        _ => {}
    }
}

pub(crate) fn has_pictures(event: &Value) -> bool {
    match event {
        Value::Object(fields) => match text(event, "type") {
            "reasoning" => false,
            "mcpToolCall" => parts(&event["result"], "content", "image").any(has_pictures),
            "localImage" | "imageView" | "imageGeneration" | "image" => {
                !fields.contains_key(pictures::KEY)
            }
            _ => fields.values().any(has_pictures),
        },
        Value::Array(items) => items.iter().any(has_pictures),
        _ => false,
    }
}
