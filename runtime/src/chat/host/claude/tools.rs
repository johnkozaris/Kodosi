use super::*;

pub(super) fn kind(name: &str) -> ToolKind {
    match name {
        "Bash" => ToolKind::Command,
        "Read" | "NotebookRead" => ToolKind::Read,
        "Edit" | "MultiEdit" | "NotebookEdit" => ToolKind::Edit,
        "Write" => ToolKind::Write,
        "Grep" | "Glob" | "LS" => ToolKind::Search,
        "WebFetch" | "WebSearch" => ToolKind::Web,
        "Agent" | "Task" => ToolKind::Agent,
        "Skill" => ToolKind::Skill,
        "AskUserQuestion" => ToolKind::Question,
        "ExitPlanMode" => ToolKind::Plan,
        _ => ToolKind::Other,
    }
}

pub(super) fn is_hidden(name: &str, input: &Value) -> bool {
    name == "ToolSearch"
        || (matches!(kind(name), ToolKind::Write | ToolKind::Edit)
            && text(input, "file_path")
                .replace('\\', "/")
                .contains("/.claude/plans/"))
}

pub(super) fn described(name: &str, input: &Value, places: &Places) -> ChatTool {
    let kind = kind(name);
    let path = [text(input, "file_path"), text(input, "notebook_path")]
        .into_iter()
        .find(|path| !path.is_empty())
        .unwrap_or_default();
    let file = places.file(path);
    let first = |keys: &[&str]| {
        keys.iter()
            .map(|key| text(input, key))
            .find(|value| !value.is_empty())
            .unwrap_or_default()
    };
    let (target, detail) = match kind {
        ToolKind::Command => {
            let command = text(input, "command");
            (
                command.lines().next().unwrap_or_default(),
                (!command.is_empty()).then(|| ToolDetail::Command {
                    command: ends_of(command, MOST_OUTPUT),
                    output: String::new(),
                    background: false,
                }),
            )
        }
        ToolKind::Read => (file.as_str(), None),
        ToolKind::Edit | ToolKind::Write if !path.is_empty() => {
            let change = if kind == ToolKind::Write {
                diff::written(text(input, "content"))
            } else if input.get("edits").is_some_and(Value::is_array) {
                list(input, "edits")
                    .map(|edit| diff::between(text(edit, "old_string"), text(edit, "new_string")))
                    .reduce(diff::Change::then)
                    .unwrap_or_else(|| diff::between("", ""))
            } else {
                diff::between(text(input, "old_string"), text(input, "new_string"))
            };
            (
                file.as_str(),
                Some(change.detail(start_of(path, MOST_TARGET * 4).to_owned())),
            )
        }
        ToolKind::Search => (first(&["pattern", "query", "path"]), None),
        ToolKind::Web => (first(&["url", "query"]), None),
        ToolKind::Agent => (
            text(input, "description"),
            Some(ToolDetail::Agent {
                name: start_of(text(input, "subagent_type"), MOST_TARGET).to_owned(),
                steps: 0,
                doing: None,
                said: String::new(),
                children: Vec::new(),
            }),
        ),
        ToolKind::Skill => (text(input, "skill"), None),
        ToolKind::Question => {
            let questions = questions(input);
            (
                list(input, "questions")
                    .next()
                    .map_or_default(|question| text(question, "question")),
                (!questions.is_empty()).then_some(ToolDetail::Question {
                    questions,
                    answers: Vec::new(),
                }),
            )
        }
        ToolKind::Plan => (
            "",
            Some(ToolDetail::Plan {
                text: start_of(text(input, "plan"), MOST_TEXT).to_owned(),
            }),
        ),
        ToolKind::Other
            if let Some((server, tool)) = name
                .strip_prefix("mcp__")
                .and_then(|name| name.split_once("__"))
                .filter(|(server, tool)| !server.is_empty() && !tool.is_empty()) =>
        {
            (tool, Some(mcp(server, tool, input)))
        }
        ToolKind::Edit | ToolKind::Write | ToolKind::Other => ("", None),
    };
    ChatTool {
        target: start_of(target, MOST_TARGET).to_owned(),
        detail,
        picture_target: pictures::target(
            matches!(kind, ToolKind::Read | ToolKind::Edit | ToolKind::Write).then_some(path),
        ),
        ..ChatTool::new(name, kind, ToolState::Preparing)
    }
}

fn questions(input: &Value) -> Vec<ChatQuestion> {
    list(input, "questions")
        .take(MOST_QUESTIONS)
        .map(|each| {
            question(
                each,
                each.get("multiSelect").and_then(Value::as_bool) == Some(true),
            )
        })
        .collect()
}

pub(super) fn finish(tool: &mut ChatTool, output: &str) {
    match &mut tool.detail {
        Some(ToolDetail::Mcp { output: shown, .. }) => mcp_text(output).clone_into(shown),
        Some(ToolDetail::Command {
            output: shown,
            background: false,
            ..
        }) => *shown = ends_of(output, MOST_OUTPUT),
        Some(ToolDetail::Agent { said, .. }) if said.is_empty() => {
            start_of(output, MOST_SAID).clone_into(said);
        }
        None if matches!(
            tool.kind,
            ToolKind::Search | ToolKind::Web | ToolKind::Other
        ) && !output.is_empty() =>
        {
            tool.detail = Some(ToolDetail::Output {
                text: ends_of(output, MOST_OUTPUT),
            });
        }
        _ => {}
    }
}

pub(super) fn fail(tool: &mut ChatTool, error: &str) {
    match &mut tool.detail {
        Some(ToolDetail::Mcp { error: shown, .. }) => mcp_text(error).clone_into(shown),
        Some(ToolDetail::Command { output, .. }) => *output = ends_of(error, MOST_OUTPUT),
        _ if !error.is_empty() => {
            tool.detail = Some(ToolDetail::Output {
                text: ends_of(error, MOST_OUTPUT),
            });
        }
        _ => {}
    }
}
