//! A chat as plain text, for an agent that takes over the work of another one.

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
};

use super::{
    ChatBody, ChatNote, ChatPerson, ChatPicture, ChatRelay, ChatSnapshot, ChatTool, ToolDetail,
    ToolKind, ToolState, TurnEnd,
};
use crate::agents::Agent;

const MOST: usize = 64 * 1024;
const HEAD: usize = 12 * 1024;
const MOST_TARGET: usize = 200;

pub(crate) fn transcript(chat: &ChatSnapshot, folders: &[PathBuf]) -> Option<String> {
    let agent = chat.facts.agent.as_deref().and_then(Agent::named);
    let mut page = Page {
        text: String::new(),
        agent: agent.map_or("Agent", Agent::label),
        folders,
    };
    for item in &chat.items {
        page.item(&item.body);
    }
    (!page.text.is_empty()).then(|| without_middle(page.text))
}

/// The text as far as it is written.
struct Page<'a> {
    text: String,
    agent: &'a str,
    /// Where the pictures and files of the chat can lie.
    folders: &'a [PathBuf],
}

impl Page<'_> {
    fn item(&mut self, body: &ChatBody) {
        let agent = self.agent;
        match body {
            ChatBody::Person {
                text,
                from_note,
                by,
                relay,
                handoff,
                pictures,
                files,
                ..
            } => {
                let who = who(by.as_ref(), relay.as_ref());
                self.paragraph(&match (relay, handoff) {
                    (Some(relay), _) if relay.count > 1 => format!(
                        "{} messages in {} from {}.",
                        relay.count, relay.project, relay.person
                    ),
                    (None, Some(handoff)) if text.is_empty() => {
                        format!("{who} handed over the work of {}.", handoff.name)
                    }
                    _ => match from_note {
                        Some(note) => format!("{who}: {}", note.plain(text)),
                        None => format!("{who}: {text}"),
                    },
                });
                self.pictures("sent", pictures);
                for file in files {
                    let kept = file_of(&file.name, self.folders);
                    let kept =
                        kept.map_or_else(|| file.name.clone(), |kept| kept.display().to_string());
                    self.step(&format!("(sent a file: {kept})"));
                }
            }
            ChatBody::Text { text, .. } => self.paragraph(&format!("{agent}: {text}")),
            ChatBody::Reasoning { .. } | ChatBody::Sources { .. } | ChatBody::CanvasFile { .. } => {
            }
            ChatBody::Pictures { pictures, text } => {
                if !text.is_empty() {
                    self.paragraph(&format!("{agent}, pictures: {text}"));
                }
                self.pictures("showed", pictures);
            }
            ChatBody::Tool { tool } => {
                match &tool.detail {
                    Some(ToolDetail::Plan { text }) if !text.is_empty() => {
                        self.paragraph(&format!("{agent}, plan: {text}"));
                    }
                    _ => self.step(&step_of(tool)),
                }
                self.pictures("got", &tool.pictures);
            }
            ChatBody::Turn { end, .. } => match end {
                TurnEnd::Done => {}
                TurnEnd::Stopped => self.step("(stopped)"),
                TurnEnd::Failed => self.step("(failed)"),
                TurnEnd::Refused => self.step("(not allowed)"),
            },
            ChatBody::Note { note } => self.note(note),
        }
    }

    fn note(&mut self, note: &ChatNote) {
        match note {
            ChatNote::Compacted => self.step("(it compacted the conversation)"),
            ChatNote::Reverted => self.step("(conversation reverted, file changes remain)"),
            ChatNote::SignedOut => self.step("(signed out)"),
            ChatNote::Recap { text } => {
                self.paragraph(&format!("{}, recap: {text}", self.agent));
            }
            ChatNote::Failed { error, text } => {
                let why = [error.to_string(), text.clone()];
                let known = why.into_iter().find(|why| !why.trim().is_empty());
                if let Some(why) = known {
                    self.step(&format!("(failed: {why})"));
                }
            }
        }
    }

    fn pictures(&mut self, did: &str, pictures: &[ChatPicture]) {
        for picture in pictures {
            let kept = file_of(&picture.name, self.folders);
            self.step(&match kept {
                Some(file) => format!("({did} a picture: {})", file.display()),
                None => format!("({did} a picture)"),
            });
        }
    }

    fn paragraph(&mut self, words: &str) {
        if !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        self.text.push_str(words.trim_end());
    }

    fn step(&mut self, words: &str) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str("  ");
        self.text.push_str(words);
    }
}

/// The start and the end of a long text.
fn without_middle(text: String) -> String {
    if text.len() <= MOST {
        return text;
    }
    let head_cap = text.floor_char_boundary(HEAD);
    let head_end = text[..head_cap]
        .rfind("\n\n")
        .filter(|&at| at >= HEAD / 2)
        .or_else(|| text[..head_cap].rfind('\n').filter(|&at| at >= HEAD / 2))
        .unwrap_or(head_cap);
    let tail_floor = text.ceil_char_boundary(text.len() - (MOST - HEAD));
    let tail_start = text[tail_floor..]
        .find('\n')
        .filter(|&offset| offset < 256)
        .map_or(tail_floor, |offset| tail_floor + offset + 1);
    let omitted_kb = tail_start.saturating_sub(head_end).div_ceil(1024);
    let head = text[..head_end].trim_end();
    let tail = text[tail_start..].trim_start_matches('\n');
    format!("{head}\n\n(… middle of conversation omitted: ~{omitted_kb} KB …)\n\n{tail}")
}

fn who(by: Option<&ChatPerson>, relay: Option<&ChatRelay>) -> String {
    let Some(relay) = relay else {
        return by.map_or("User", |by| by.name.as_str()).to_owned();
    };
    let mut who = relay.person.clone();
    if !relay.agent_label.is_empty() {
        let owner = match relay.person.as_str() {
            "" => "your agent".to_owned(),
            person => format!("agent of {person}"),
        };
        who = match relay.session.as_str() {
            "" => format!("{} ({owner})", relay.agent_label),
            session => format!("{} ({session}, {owner})", relay.agent_label),
        };
    }
    if !relay.project.is_empty() {
        who.push_str(" in ");
        who.push_str(&relay.project);
    }
    who
}

fn file_of(name: &str, folders: &[PathBuf]) -> Option<PathBuf> {
    let name = Path::new(name);
    let own = name.file_name().filter(|own| *own == name.as_os_str())?;
    folders
        .iter()
        .map(|folder| folder.join(own))
        .find(|file| file.is_file())
}

fn step_of(tool: &ChatTool) -> String {
    let verb = match tool.kind {
        ToolKind::Command => "ran",
        ToolKind::Read => "read",
        ToolKind::Edit => "changed",
        ToolKind::Write => "wrote",
        ToolKind::Search => "searched",
        ToolKind::Web => "fetched",
        ToolKind::Agent => "helper",
        ToolKind::Skill => "skill",
        ToolKind::Question => "asked",
        ToolKind::Plan => "plan",
        ToolKind::Other => tool.name.as_str(),
    };
    let target = match &tool.detail {
        Some(ToolDetail::Command { command, .. }) => command.lines().next().unwrap_or_default(),
        _ => tool.target.as_str(),
    };
    let mut line = format!(
        "{verb} {}",
        &target[..target.floor_char_boundary(MOST_TARGET)]
    );
    if let Some(ToolDetail::Change { files }) = &tool.detail {
        let added: u64 = files.iter().map(|file| u64::from(file.added)).sum();
        let removed: u64 = files.iter().map(|file| u64::from(file.removed)).sum();
        let _ = write!(line, " (+{added} -{removed})");
    }
    match tool.state {
        ToolState::Failed => line.push_str(" (failed)"),
        ToolState::Denied => line.push_str(" (not allowed)"),
        ToolState::Stopped => line.push_str(" (stopped)"),
        ToolState::Asking => line.push_str(" (waits for an answer)"),
        ToolState::Preparing | ToolState::Running | ToolState::Done => {}
    }
    line.truncate(line.trim_end().len());
    line
}
