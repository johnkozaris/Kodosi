use super::*;

pub(super) const DRAWS: &str = "image_generation";

pub(super) fn described(data: &Value, places: &Places) -> ChatTool {
    let name = text(data, "toolName");
    let arguments = &data["arguments"];
    let server = words(data, "mcpServerDisplayName").or_else(|| words(data, "mcpServerName"));
    let file = || places.file(text(arguments, "path"));
    let mut picture_target = String::new();
    let (kind, target, detail) = match name {
        _ if server.is_some() || !text(data, "mcpToolName").is_empty() => {
            let tool = words(data, "mcpToolName")
                .unwrap_or_else(|| start_of(name, MOST_TARGET).to_owned());
            let detail = mcp(server.as_deref().unwrap_or_default(), &tool, arguments);
            (ToolKind::Other, tool, Some(detail))
        }
        "bash" | "powershell" => {
            let command = text(arguments, "command");
            (
                ToolKind::Command,
                command.to_owned(),
                Some(ToolDetail::Command {
                    command: start_of(command, MOST_OUTPUT).to_owned(),
                    output: String::new(),
                    background: false,
                }),
            )
        }
        "view" => (ToolKind::Read, file(), None),
        "glob" | "grep" | "rg" => (
            ToolKind::Search,
            text(arguments, "pattern").to_owned(),
            None,
        ),
        "edit" => (
            ToolKind::Edit,
            file(),
            change_of(
                text(arguments, "old_str"),
                text(arguments, "new_str"),
                text(arguments, "path"),
            ),
        ),
        "create" => (
            ToolKind::Write,
            file(),
            Some(
                diff::written(text(arguments, "file_text"))
                    .detail(text(arguments, "path").to_owned()),
            ),
        ),
        "apply_patch" => {
            let patch = arguments.as_str().unwrap_or_default();
            let kind = if patch.contains("*** Add File:") {
                ToolKind::Write
            } else {
                ToolKind::Edit
            };
            let (names, images) = patched(patch, places);
            picture_target = images;
            (kind, names, None)
        }
        "web_fetch" => (ToolKind::Web, text(arguments, "url").to_owned(), None),
        "web_search" => (ToolKind::Web, text(arguments, "query").to_owned(), None),
        "task" => (
            ToolKind::Agent,
            words(arguments, "description")
                .or_else(|| words(arguments, "prompt"))
                .unwrap_or_default(),
            Some(ToolDetail::Agent {
                name: start_of(text(arguments, "agent_type"), MOST_TARGET).to_owned(),
                steps: 0,
                doing: None,
                said: String::new(),
                children: Vec::new(),
            }),
        ),
        "ask_user" => (
            ToolKind::Question,
            text(arguments, "message").to_owned(),
            Form::copilot(arguments).map(|(questions, _)| ToolDetail::Question {
                questions,
                answers: Vec::new(),
            }),
        ),
        "exit_plan_mode" => (
            ToolKind::Plan,
            String::new(),
            Some(text(arguments, "summary"))
                .filter(|summary| !summary.trim().is_empty())
                .map(|summary| ToolDetail::Plan {
                    text: start_of(summary, MOST_TEXT).to_owned(),
                }),
        ),
        "sql" => (
            ToolKind::Other,
            text(arguments, "description").to_owned(),
            None,
        ),
        "skill" => (
            ToolKind::Skill,
            words(arguments, "skill")
                .or_else(|| words(arguments, "uri"))
                .unwrap_or_else(|| text(data, "toolTitle").to_owned()),
            None,
        ),
        DRAWS => (
            ToolKind::Other,
            words(arguments, "prompt").unwrap_or_else(|| text(data, "toolTitle").to_owned()),
            None,
        ),
        _ => (ToolKind::Other, text(data, "toolTitle").to_owned(), None),
    };
    if name != "apply_patch" && matches!(kind, ToolKind::Read | ToolKind::Edit | ToolKind::Write) {
        picture_target = pictures::target([text(arguments, "path")]);
    }
    ChatTool {
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail,
        picture_target,
        ..ChatTool::new(name, kind, ToolState::Running)
    }
}

fn patched(patch: &str, places: &Places) -> (String, String) {
    let mut targets = Vec::new();
    let mut written = Vec::new();
    for line in patch.lines() {
        if let Some(path) = line
            .strip_prefix("*** Update File: ")
            .or_else(|| line.strip_prefix("*** Add File: "))
        {
            targets.push(places.file(path));
            written.push(path);
        } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
            targets.push(places.file(path));
        }
    }
    (targets.join(", "), pictures::target(written))
}

pub(super) fn saved_pictures(data: &Value, drew: bool) -> Option<String> {
    let mut files = pictures::target(list(data, "pictureFiles").filter_map(Value::as_str));
    if drew && files.is_empty() {
        files = pictures::target(
            text(&data["result"], "content")
                .lines()
                .filter_map(|line| line.strip_prefix("saved_to:").map(str::trim)),
        );
    }
    (!files.is_empty()).then_some(files)
}

pub(super) fn is_picture(attached: &Value) -> bool {
    let path = text(attached, "path").to_ascii_lowercase();
    attached.get(pictures::KEY).is_some()
        || text(attached, "type") == "file"
            && [".png", ".jpg", ".jpeg", ".gif", ".webp"]
                .iter()
                .any(|kind| path.ends_with(kind))
}

pub(super) fn change(given: &str, path: &str) -> Option<ToolDetail> {
    let mut files = Vec::new();
    let mut current_path = None;
    let mut current = diff::Change::default();
    let mut in_hunk = false;
    for line in given.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            if !current.lines.is_empty() {
                files.push(std::mem::take(&mut current).file(current_path.unwrap_or(path)));
                if files.len() == diff::MOST_FILES {
                    break;
                }
            }
            in_hunk = false;
            current_path = rest
                .split_once(" b")
                .map(|(_, b)| b)
                .filter(|b| b.starts_with('/'));
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk {
            current.hunk_line(line);
        } else if let Some(file) = line.strip_prefix("+++ b")
            && file.starts_with('/')
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("+++ ")
            && file != "/dev/null"
        {
            current_path = Some(file);
        } else if let Some(file) = line.strip_prefix("--- a")
            && file.starts_with('/')
            && current_path.is_none()
        {
            current_path = Some(file);
        }
    }
    if !current.lines.is_empty() {
        files.push(current.file(current_path.unwrap_or(path)));
    }
    if files.len() == 1 && !path.is_empty() {
        files[0].path = start_of(path, MOST_TARGET).to_owned();
    }
    diff::detail_many(files)
}

fn change_of(old: &str, new: &str, path: &str) -> Option<ToolDetail> {
    if old.is_empty() && new.is_empty() {
        return None;
    }
    Some(diff::between(old, new).detail(path.to_owned()))
}
