//! What a call of Antigravity is, in words of the chat.

use serde_json::Value;

use crate::chat::{
    host::{
        MOST_OUTPUT, MOST_TARGET, MOST_TEXT,
        agents::diff,
        cut::{ends_of, start_of},
        json::{list, parts, text, words},
        mcp::for_person,
        pictures,
        places::Places,
    },
    items::ChatPicture,
    steps::{ChatTool, ToolDetail, ToolKind, ToolState},
};

pub(super) const ASK_QUESTION: &str = "ask_question";
const INVOKE_SUBAGENT: &str = "invoke_subagent";

pub(super) fn described(update: &Value) -> ChatTool {
    let kind = match (text(update, "name"), text(update, "kind")) {
        (ASK_QUESTION, _) => ToolKind::Question,
        (INVOKE_SUBAGENT, _) => ToolKind::Agent,
        (_, "read") => ToolKind::Read,
        (_, "edit" | "delete" | "move") => ToolKind::Edit,
        (_, "search") => ToolKind::Search,
        (_, "execute") => ToolKind::Command,
        (_, "fetch") => ToolKind::Web,
        _ => ToolKind::Other,
    };
    let input = &update["rawInput"];
    let name = words(update, "name").unwrap_or_else(|| text(update, "kind").to_owned());
    ChatTool {
        detail: match kind {
            ToolKind::Command => Some(ToolDetail::command("")),
            ToolKind::Agent => Some(ToolDetail::helper(text(input, "TypeName"))),
            _ => None,
        },
        ..ChatTool::new(&name, kind, ToolState::Preparing)
    }
}

/// Brings a step up to date with what the agent says of it.
pub(super) fn news(tool: &mut ChatTool, update: &Value, places: &Places) {
    let deletes = text(update, "kind") == "delete";
    tool.state = state_of(update, tool.state);
    if let Some(subject) = subject_of(update, places) {
        start_of(&subject, MOST_TARGET).clone_into(&mut tool.target);
    }
    if matches!(tool.kind, ToolKind::Read | ToolKind::Edit | ToolKind::Write) && !deletes {
        let names =
            pictures::target(list(update, "locations").map(|location| text(location, "path")));
        if !names.is_empty() {
            tool.picture_target = names;
        }
    }
    let printed = printed_in(update);
    match &mut tool.detail {
        Some(ToolDetail::Command {
            command, output, ..
        }) => {
            if let Some(line) = command_line(update) {
                start_of(line, MOST_OUTPUT).clone_into(command);
            }
            if let Some(printed) = printed {
                *output = ends_of(&printed, MOST_OUTPUT);
            }
        }
        Some(ToolDetail::Agent { said, .. }) => {
            if let Some(printed) = printed {
                *said = ends_of(&printed, MOST_TEXT);
            }
        }
        Some(ToolDetail::Question { .. }) => {}
        detail => {
            if let Some((path, lines)) = change_in(update) {
                if tool.picture_target.is_empty() && !deletes {
                    tool.picture_target = pictures::target([path.as_str()]);
                }
                if tool.kind == ToolKind::Edit && lines.removed == 0 {
                    tool.kind = ToolKind::Write;
                }
                *detail = Some(lines.detail(path));
            } else if let Some(printed) = printed.filter(|printed| !printed.trim().is_empty()) {
                *detail = Some(ToolDetail::Output {
                    text: ends_of(&printed, MOST_TEXT),
                });
            }
        }
    }
}

fn state_of(update: &Value, before: ToolState) -> ToolState {
    let exited = update["rawOutput"]["exit_code"].as_i64();
    match text(update, "status") {
        "pending" => ToolState::Preparing,
        "in_progress" => ToolState::Running,
        "completed" if exited.is_some_and(|code| code != 0) => ToolState::Failed,
        "completed" => ToolState::Done,
        "failed" if before == ToolState::Denied => ToolState::Denied,
        "failed" => ToolState::Failed,
        _ => before,
    }
}

/// What the step is about, in a few words.
fn subject_of(update: &Value, places: &Places) -> Option<String> {
    let input = &update["rawInput"];
    let place = || {
        let path = list(update, "locations").find_map(|location| words(location, "path"))?;
        Some(places.file(&path))
    };
    command_line(update)
        .map(|command| start_of(command, MOST_TARGET).to_owned())
        .or_else(place)
        .or_else(|| words(input, "query"))
        .or_else(|| words(input, "Role"))
        .or_else(|| list(input, "questions").find_map(|question| words(question, "question")))
        .or_else(|| words(update, "title"))
}

fn printed_in(update: &Value) -> Option<String> {
    let texts = || {
        let texts = parts(update, "content", "content")
            .filter_map(|content| content.pointer("/content/text").and_then(Value::as_str))
            .collect::<Vec<_>>();
        (!texts.is_empty()).then(|| texts.join("\n"))
    };
    let printed = update["rawOutput"]["output"].as_str().map(str::to_owned);
    printed
        .or_else(texts)
        .map(|printed| command_output(&printed))
}

/// The file that the step changes, and how.
fn change_in(update: &Value) -> Option<(String, diff::Change)> {
    parts(update, "content", "diff")
        .map(|content| {
            let new = text(content, "newText");
            let change = match content["oldText"].as_str() {
                Some(old) => diff::between(old, new),
                None => diff::written(new),
            };
            (text(content, "path").to_owned(), change)
        })
        .reduce(|(path, first), (_, next)| (path, first.then(next)))
}

pub(super) fn command_line(update: &Value) -> Option<&str> {
    update["rawInput"]["CommandLine"]
        .as_str()
        .or_else(|| update["args"]["CommandLine"].as_str())
}

fn command_output(printed: &str) -> String {
    let printed = printed
        .split_once("\nCommand output:\n")
        .map_or(printed, |(_, output)| output);
    printed.replace("\r\n", "\n").trim_end().to_owned()
}

pub(super) fn content_text(update: &Value) -> Option<&str> {
    let content = update.get("content")?;
    (text(content, "type") == "text").then(|| text(content, "text"))
}

pub(super) fn pictures_of(update: &Value) -> (Option<Vec<ChatPicture>>, Vec<ChatPicture>) {
    if !update["content"].is_array() {
        return (None, Vec::new());
    }
    let blocks = parts(update, "content", "content").map(|part| &part["content"]);
    let shown = blocks.filter(|block| text(block, "type") == "image");
    let (for_person, looked_at) = pictures::split(
        shown.map(|block| (for_person(block), pictures::of(block).unwrap_or_default())),
    );
    (Some(looked_at), for_person)
}
