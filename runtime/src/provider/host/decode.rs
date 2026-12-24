//! What a person reads of a saved conversation.

use std::collections::HashSet;

use serde_json::Value;

use crate::provider::{ConversationEntry, Provider};

const MAX_PREVIEW_BYTES: usize = 1024 * 1024 - 1024;
/// The first of these that a tool was given says what it did.
const TOLD: [&str; 7] = [
    "command",
    "filePath",
    "file_path",
    "path",
    "description",
    "query",
    "intent",
];

#[derive(Default)]
struct Preview {
    entries: Vec<ConversationEntry>,
    encoded_bytes: usize,
    tools: HashSet<String>,
}

pub(super) fn conversation(
    provider: Provider,
    raw: &str,
) -> Result<Vec<ConversationEntry>, String> {
    let mut preview = Preview::default();
    for (index, line) in raw.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: Value = serde_json::from_str(line)
            .map_err(|error| format!("Malformed transcript record {}: {error}", index + 1))?;
        if !record.is_object() {
            return Err(format!("Transcript record {} is not an object", index + 1));
        }
        match provider {
            Provider::Claude => preview.claude(&record)?,
            Provider::Copilot => preview.copilot(&record)?,
        }
    }
    Ok(preview.entries)
}

impl Preview {
    fn claude(&mut self, record: &Value) -> Result<(), String> {
        if let Some(text) = claude_user_text(record) {
            return self.push("user", text, None);
        }
        if record["type"] != "assistant" {
            return Ok(());
        }
        for block in each(&record["message"]["content"]) {
            match block["type"].as_str() {
                Some("text") => self.push("assistant", text_content(&block["text"]), None)?,
                Some("tool_use") => self.tool(&block["name"], &block["input"])?,
                _ => {}
            }
        }
        Ok(())
    }

    fn copilot(&mut self, record: &Value) -> Result<(), String> {
        let data = &record["data"];
        match record["type"].as_str() {
            Some("user.message") => self.push("user", text_content(&data["content"]), None)?,
            Some("assistant.message") => {
                self.push("assistant", text_content(&data["content"]), None)?;
                for request in each(&data["toolRequests"]) {
                    self.is_new(&request["toolCallId"]);
                    self.tool(&request["name"], &request["arguments"])?;
                }
            }
            Some("tool.execution_start") => {
                if self.is_new(&data["toolCallId"]) {
                    self.tool(&data["toolName"], &data["arguments"])?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A tool that was asked for and then started counts once.
    fn is_new(&mut self, tool: &Value) -> bool {
        let id = tool.as_str().map(str::to_owned);
        id.is_none_or(|id| self.tools.insert(id))
    }

    fn tool(&mut self, name: &Value, arguments: &Value) -> Result<(), String> {
        let mut told = TOLD.iter().filter_map(|key| arguments[*key].as_str());
        let summary = told.find(|text| !text.is_empty());
        let mut summary = redact(summary.unwrap_or_default());
        if summary.len() > 1024 {
            summary.truncate(summary.floor_char_boundary(1024));
            summary.push('…');
        }
        let name = name.as_str().unwrap_or("tool");
        self.push("tool_use", summary, Some(name.to_owned()))
    }

    fn push(
        &mut self,
        role: &str,
        content: String,
        tool_name: Option<String>,
    ) -> Result<(), String> {
        if content.is_empty() && tool_name.is_none() {
            return Ok(());
        }
        let entry = ConversationEntry {
            role: role.to_owned(),
            content,
            tool_name,
        };
        let encoded = serde_json::to_vec(&entry).map_err(|error| error.to_string())?;
        self.encoded_bytes += encoded.len() + 1;
        if self.encoded_bytes > MAX_PREVIEW_BYTES {
            return Err(
                "Decoded conversation exceeds the preview byte limit; request fewer records"
                    .to_owned(),
            );
        }
        self.entries.push(entry);
        Ok(())
    }
}

fn each(list: &Value) -> impl Iterator<Item = &Value> {
    list.as_array().into_iter().flatten()
}

fn text_content(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let texts = each(content).filter(|block| block["type"] == "text");
    let texts = texts.filter_map(|block| block["text"].as_str());
    texts.collect::<Vec<_>>().join("\n")
}

pub(super) fn claude_user_text(record: &Value) -> Option<String> {
    if record["isMeta"] == true || record["isCompactSummary"] == true {
        return None;
    }
    let content = match record["type"].as_str()? {
        "user" => &record["message"]["content"],
        // Claude stores mid-turn prompts alongside task notifications and other attachments.
        "attachment" => {
            let item = &record["attachment"];
            if item["type"] != "queued_command"
                || item["commandMode"] != "prompt"
                || item["origin"]["kind"] != "human"
                || record["isSidechain"] == true
            {
                return None;
            }
            &item["prompt"]
        }
        _ => return None,
    };
    let text = text_content(content);
    claude_prompt(&text).then_some(text)
}

pub(crate) fn claude_prompt(text: &str) -> bool {
    let text = text.trim_start();
    if text.is_empty() || text.starts_with("[Request interrupted") {
        return false;
    }
    let Some(rest) = text.strip_prefix('<') else {
        return true;
    };
    let name = rest
        .split(|c: char| c == '>' || c.is_ascii_whitespace())
        .next()
        .unwrap_or_default();
    !name.starts_with("local-command")
        && !matches!(
            name,
            "command-name"
                | "command-message"
                | "command-args"
                | "bash-input"
                | "bash-stdout"
                | "bash-stderr"
                | "task-notification"
                | "teammate-message"
                | "system-reminder"
                | "ide_opened_file"
                | "ide_selection"
        )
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
