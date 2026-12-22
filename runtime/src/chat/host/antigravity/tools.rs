use super::*;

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
    let input = update.get("rawInput").unwrap_or(&Value::Null);
    let name = words(update, "name").unwrap_or_else(|| text(update, "kind").to_owned());
    ChatTool {
        detail: match kind {
            ToolKind::Command => Some(ToolDetail::Command {
                command: String::new(),
                output: String::new(),
                background: false,
            }),
            ToolKind::Agent => Some(ToolDetail::Agent {
                name: start_of(text(input, "TypeName"), MOST_TARGET).to_owned(),
                steps: 0,
                doing: None,
                said: String::new(),
                children: Vec::new(),
            }),
            _ => None,
        },
        ..ChatTool::new(&name, kind, ToolState::Preparing)
    }
}

pub(super) fn news(tool: &mut ChatTool, update: &Value, places: &Places) {
    let input = update.get("rawInput").unwrap_or(&Value::Null);
    let output = update.get("rawOutput").unwrap_or(&Value::Null);
    let exited = output.get("exit_code").and_then(Value::as_i64);
    tool.state = match text(update, "status") {
        "pending" => ToolState::Preparing,
        "in_progress" => ToolState::Running,
        "completed" if exited.is_some_and(|code| code != 0) => ToolState::Failed,
        "completed" => ToolState::Done,
        "failed" if tool.state == ToolState::Denied => ToolState::Denied,
        "failed" => ToolState::Failed,
        _ => tool.state,
    };
    let command = command_line(update);
    let place = list(update, "locations")
        .find_map(|location| words(location, "path"))
        .map(|path| places.file(&path));
    let subject = command
        .map(|command| start_of(command, MOST_TARGET).to_owned())
        .or(place)
        .or_else(|| words(input, "query"))
        .or_else(|| words(input, "Role"))
        .or_else(|| list(input, "questions").find_map(|question| words(question, "question")))
        .or_else(|| words(update, "title"));
    if let Some(subject) = subject {
        start_of(&subject, MOST_TARGET).clone_into(&mut tool.target);
    }
    if matches!(tool.kind, ToolKind::Read | ToolKind::Edit | ToolKind::Write)
        && text(update, "kind") != "delete"
    {
        let names =
            pictures::target(list(update, "locations").map(|location| text(location, "path")));
        if !names.is_empty() {
            tool.picture_target = names;
        }
    }
    let printed = output
        .get("output")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .or_else(|| {
            let texts = list(update, "content")
                .filter(|content| text(content, "type") == "content")
                .filter_map(|content| content.pointer("/content/text").and_then(Value::as_str))
                .collect::<Vec<_>>();
            (!texts.is_empty()).then(|| texts.join("\n"))
        })
        .map(|printed| command_output(&printed));
    let change = list(update, "content")
        .filter(|content| text(content, "type") == "diff")
        .map(|content| {
            let old = content.get("oldText").and_then(Value::as_str);
            let new = text(content, "newText");
            (
                text(content, "path").to_owned(),
                old.map_or_else(|| diff::written(new), |old| diff::between(old, new)),
            )
        })
        .reduce(|(path, first), (_, next)| (path, first.then(next)));
    match &mut tool.detail {
        Some(ToolDetail::Command {
            command: shown,
            output,
            ..
        }) => {
            if let Some(command) = command {
                start_of(command, MOST_OUTPUT).clone_into(shown);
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
            if let Some((path, lines)) = change {
                if tool.picture_target.is_empty() && text(update, "kind") != "delete" {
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
    let Some(content) = update.get("content").and_then(Value::as_array) else {
        return (None, Vec::new());
    };
    let (for_person, looked_at): (Vec<_>, Vec<_>) = content
        .iter()
        .filter(|part| text(part, "type") == "content")
        .map(|part| &part["content"])
        .filter(|block| text(block, "type") == "image")
        .map(|block| {
            let audience = list(&block["annotations"], "audience")
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            let alone = audience.contains(&"user") && !audience.contains(&"assistant");
            (alone, pictures::of(block).unwrap_or_default())
        })
        .partition(|(alone, _)| *alone);
    let pictures = |shown: Vec<(bool, ChatPicture)>| {
        shown
            .into_iter()
            .map(|(_, picture)| picture)
            .collect::<Vec<_>>()
    };
    (Some(pictures(looked_at)), pictures(for_person))
}
