//! What a person reads of a saved conversation.

use std::{collections::HashSet, slice};

use serde_json::{Value, json};

use super::{claude, storage::unknown};
use crate::{
    Result,
    chat::{codex_command, in_words},
    provider::ConversationEntry,
};

/// The first of these that a tool was given says what it did.
const TOLD: [&str; 8] = [
    "command",
    "filePath",
    "file_path",
    "path",
    "description",
    "query",
    "intent",
    "prompt",
];

#[derive(Default)]
pub(super) struct Preview {
    entries: Vec<ConversationEntry>,
    tools: HashSet<String>,
}

/// How a provider writes one record of its file.
pub(super) type Record = fn(&mut Preview, &Value);

pub(super) fn records(raw: &str, read: Record) -> Result<Vec<ConversationEntry>> {
    let mut preview = Preview::default();
    for line in raw.lines().filter(|line| !line.trim().is_empty()) {
        let record: Value = serde_json::from_str(line).map_err(unknown)?;
        if !record.is_object() {
            return Err(unknown("a record is no object"));
        }
        read(&mut preview, &record);
    }
    Ok(preview.entries)
}

/// What Codex tells of a conversation, the newest first: its items, or whole turns of them.
pub(super) fn codex(told: &Value) -> Vec<ConversationEntry> {
    let mut preview = Preview::default();
    for part in told.as_array().into_iter().flatten().rev() {
        let turn = part["items"].as_array();
        for item in turn.map_or(slice::from_ref(&part["item"]), Vec::as_slice) {
            preview.codex(item);
        }
    }
    preview.entries
}

impl Preview {
    pub(super) fn claude(&mut self, record: &Value) {
        if let Some(text) = claude::said(record) {
            return self.push("user", text, None);
        }
        // Claude Code itself writes some lines in the place of the model.
        if record["type"] != "assistant" || record["message"]["model"] == "<synthetic>" {
            return;
        }
        for block in each(&record["message"]["content"]) {
            match block["type"].as_str() {
                Some("text") => self.push("assistant", text_content(&block["text"]), None),
                Some("tool_use") => self.tool(&block["name"], &block["input"]),
                _ => {}
            }
        }
    }

    pub(super) fn copilot(&mut self, record: &Value) {
        let data = &record["data"];
        match record["type"].as_str() {
            Some("user.message") => {
                self.push("user", in_words(&text_content(&data["content"])), None);
            }
            Some("assistant.message") => {
                self.push("assistant", text_content(&data["content"]), None);
                for request in each(&data["toolRequests"]) {
                    self.is_new(&request["toolCallId"]);
                    self.tool(&request["name"], &request["arguments"]);
                }
            }
            Some("tool.execution_start") => {
                if self.is_new(&data["toolCallId"]) {
                    self.tool(&data["toolName"], &data["arguments"]);
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, item: &Value) {
        match item["type"].as_str() {
            Some("userMessage") => {
                self.push("user", in_words(&text_content(&item["content"])), None);
            }
            Some("agentMessage" | "plan") => {
                self.push("assistant", text_content(&item["text"]), None);
            }
            Some("commandExecution") => {
                let command = codex_command(item["command"].as_str().unwrap_or_default());
                self.tool(&"shell".into(), &json!({"command": command}));
            }
            Some("fileChange") => {
                for change in each(&item["changes"]) {
                    self.tool(&"apply_patch".into(), change);
                }
            }
            Some("mcpToolCall" | "dynamicToolCall") => {
                self.tool(&item["tool"], &item["arguments"]);
            }
            Some("collabAgentToolCall") => self.tool(&item["tool"], item),
            Some("webSearch" | "imageView") => self.tool(&item["type"], item),
            _ => {}
        }
    }

    /// A tool that was asked for and then started counts once.
    fn is_new(&mut self, tool: &Value) -> bool {
        let id = tool.as_str().map(str::to_owned);
        id.is_none_or(|id| self.tools.insert(id))
    }

    fn tool(&mut self, name: &Value, arguments: &Value) {
        let mut told = TOLD.iter().filter_map(|key| arguments[*key].as_str());
        let summary = told.find(|text| !text.is_empty());
        let mut summary = redact(summary.unwrap_or_default());
        if summary.len() > 1024 {
            summary.truncate(summary.floor_char_boundary(1024));
            summary.push('…');
        }
        let name = name.as_str().unwrap_or("tool");
        self.push("tool_use", summary, Some(name.to_owned()));
    }

    fn push(&mut self, role: &str, content: String, tool_name: Option<String>) {
        if content.is_empty() && tool_name.is_none() {
            return;
        }
        self.entries.push(ConversationEntry {
            role: role.to_owned(),
            content,
            tool_name,
        });
    }
}

pub(super) fn each(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

pub(super) fn text_content(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let texts = each(content).filter(|block| block["type"] == "text");
    let texts = texts.filter_map(|block| block["text"].as_str());
    texts.collect::<Vec<_>>().join("\n")
}

fn redact(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut redact_next = false;
    for segment in value.split_inclusive(char::is_whitespace) {
        let token = segment.trim_end_matches(char::is_whitespace);
        let whitespace = &segment[token.len()..];
        if redact_next {
            output.push_str("<redacted>");
            redact_next = false;
        } else if ["gho_", "ghp_", "ghs_", "ghu_", "ghr_", "github_pat_", "sk-"]
            .iter()
            .any(|prefix| token.starts_with(prefix) && token.len() > prefix.len() + 4)
        {
            output.push_str("<redacted>");
        } else if let Some((name, _)) = token.split_once('=')
            && ["TOKEN", "KEY", "SECRET", "PASSWORD", "PASSWD"]
                .iter()
                .any(|key| name.to_ascii_uppercase().contains(key))
        {
            output.push_str(name);
            output.push_str("=<redacted>");
        } else {
            output.push_str(token);
            redact_next =
                token.eq_ignore_ascii_case("Bearer") || token.eq_ignore_ascii_case("Basic");
        }
        output.push_str(whitespace);
    }
    output
}
