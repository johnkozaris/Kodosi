use super::*;

pub(super) fn end(tool: &mut ChatTool, item: &Value, done: bool) {
    tool.state = state_of(item, done);
    if let Some(ToolDetail::Command {
        output, background, ..
    }) = &mut tool.detail
    {
        *background = false;
        if let Some(whole) = item.get("aggregatedOutput").and_then(Value::as_str) {
            *output = ends_of(whole, MOST_OUTPUT);
        }
    }
}

pub(super) fn state_of(item: &Value, done: bool) -> ToolState {
    match text(item, "status") {
        "completed" => ToolState::Done,
        "failed" => ToolState::Failed,
        "declined" => ToolState::Denied,
        "interrupted" => ToolState::Stopped,
        "" if done && matches!(text(item, "type"), "webSearch" | "imageView") => ToolState::Done,
        _ => ToolState::Running,
    }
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
        *ms = item.get("durationMs").and_then(Value::as_u64);
    }
    detail
}

pub(super) fn command(item: &Value, places: &Places) -> ChatTool {
    let actions = list(item, "commandActions").collect::<Vec<_>>();
    // The provider can classify just the last read in a compound shell command.
    // Use those actions for the label, and the original command for inspection.
    let actual = text(item, "command");
    let summary = joined(
        actions.iter().map(|action| text(action, "command")),
        "\n",
        if actual.is_empty() {
            MOST_OUTPUT
        } else {
            MOST_TARGET
        },
    );
    let command = if actual.is_empty() { &summary } else { actual };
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
        let label = if summary.is_empty() { actual } else { &summary };
        (ToolKind::Command, start_of(label, MOST_TARGET).to_owned())
    };
    ChatTool {
        target: start_of(&target, MOST_TARGET).to_owned(),
        detail: Some(ToolDetail::Command {
            command: start_of(command, MOST_OUTPUT).to_owned(),
            output: String::new(),
            background: false,
        }),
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

pub(super) fn plan(words: &str, done: bool) -> ChatBody {
    let state = if done {
        ToolState::Done
    } else {
        ToolState::Running
    };
    ChatBody::Tool {
        tool: Box::new(ChatTool {
            detail: Some(ToolDetail::Plan {
                text: start_of(words, MOST_TEXT).to_owned(),
            }),
            ..ChatTool::new("plan", ToolKind::Plan, state)
        }),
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
            let (for_person, looked_at): (Vec<_>, Vec<_>) = list(&item["result"], "content")
                .filter(|block| text(block, "type") == "image")
                .filter_map(|block| Some((for_person(block), pictures::of(block)?)))
                .partition(|(for_person, _)| *for_person);
            let pictures = |shown: Vec<(bool, ChatPicture)>| {
                shown.into_iter().map(|(_, picture)| picture).collect()
            };
            (pictures(looked_at), pictures(for_person))
        }
        _ => (Vec::new(), Vec::new()),
    }
}

fn for_person(block: &Value) -> bool {
    let audience = list(&block["annotations"], "audience")
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    audience.contains(&"user") && !audience.contains(&"assistant")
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
                        let data = fields.get("result").and_then(Value::as_str)?;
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
            "mcpToolCall" => list(&event["result"], "content")
                .filter(|block| text(block, "type") == "image")
                .any(has_pictures),
            "localImage" | "imageView" | "imageGeneration" | "image" => {
                !fields.contains_key(pictures::KEY)
            }
            _ => fields.values().any(has_pictures),
        },
        Value::Array(items) => items.iter().any(has_pictures),
        _ => false,
    }
}
