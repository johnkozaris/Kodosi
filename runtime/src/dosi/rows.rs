//! Shared ordering and summaries for Dosi. Only metadata crosses the bridge.

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

use super::{DosiAction, DosiTargetKind as Target, DosiToolStatus as Status};

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Person,
    Text,
    Reasoning,
    Tool,
    Question,
    Notice,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Item {
    turn: String,
    computer: Option<String>,
    kind: Kind,
    #[serde(default)]
    empty: bool,
    #[serde(default)]
    live: bool,
    #[serde(default)]
    answered: bool,
    file: Option<(String, String)>,
    #[serde(default)]
    at: i64,
    seconds: Option<u32>,
    status: Option<Status>,
    action: Option<DosiAction>,
    target: Option<(Target, String)>,
}

/// The items of the conversation, and the turn among them that runs.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Thread {
    turn: Option<String>,
    items: Vec<Item>,
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Display {
    Item,
    Work,
    File,
    Footer,
}

#[derive(Serialize)]
pub struct Row {
    kind: Display,
    items: Vec<usize>,
    /// The original turn's first item, for the local date divider and author.
    #[serde(skip_serializing_if = "Option::is_none")]
    start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    work: Option<Box<Work>>,
}

/// All offsets refer to this row's items. A file card or a question can
/// separate consecutive steps from their positions in the full conversation.
#[derive(Default, Serialize)]
struct Work {
    failed: usize,
    running: bool,
    /// What the steps do together, while one of them runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<String>,
    seconds: u32,
    marks: Vec<usize>,
    touched: Vec<usize>,
    edits: Vec<usize>,
}

impl Work {
    fn summarize(group: &[usize], items: &[Item]) -> Self {
        let mut work = Self::default();
        let mut seen = HashSet::new();
        let entries = || group.iter().map(|&index| &items[index]);
        let has_named = |kind| {
            entries().any(|item| {
                item.kind == Kind::Tool
                    && matches!(&item.target, Some((k, name)) if *k == kind && !name.is_empty())
            })
        };
        let has_terminal = has_named(Target::Terminal);
        let has_project = has_named(Target::Project);
        for (offset, item) in entries().enumerate() {
            if let Some(seconds) = item.seconds.filter(|_| item.kind == Kind::Reasoning) {
                work.seconds = work.seconds.saturating_add(seconds);
            }
            if item.kind != Kind::Tool {
                continue;
            }
            work.failed += usize::from(item.status == Some(Status::Failed));
            work.running |= item.status == Some(Status::Running);
            let Some((kind, value)) = &item.target else {
                continue;
            };
            if *kind == Target::File {
                if item.status == Some(Status::Done)
                    && matches!(item.action, Some(DosiAction::Write | DosiAction::Edit))
                    && !value.is_empty()
                    && seen.insert((kind, value))
                {
                    work.edits.push(offset);
                }
                continue;
            }
            let touched = matches!(kind, Target::Terminal | Target::Project) && !value.is_empty();
            let mark = match kind {
                Target::Terminals => !has_terminal,
                Target::Projects => !has_project,
                Target::Agent => !value.is_empty() || item.action == Some(DosiAction::Look),
                _ => touched,
            };
            if !mark || !seen.insert((kind, value)) {
                continue;
            }
            if work.marks.len() < 4 {
                work.marks.push(offset);
            }
            if touched && work.touched.len() < 3 {
                work.touched.push(offset);
            }
        }
        if work.running {
            work.summary = Some(crate::deeds::doing(
                entries().filter_map(|item| item.action),
                entries().filter_map(|item| item.target.as_ref()),
            ));
        }
        if work.seconds == 0
            && let (Some(first), Some(last)) = (entries().next(), entries().next_back())
        {
            let elapsed = last.at.saturating_sub(first.at);
            work.seconds = u32::try_from(elapsed / 1000).unwrap_or_default();
        }
        work
    }
}

#[derive(Default)]
struct Conversation {
    rows: Vec<Row>,
    files: HashMap<(String, String), usize>,
    start: Option<usize>,
}

impl Conversation {
    fn push(&mut self, kind: Display, index: usize) {
        self.rows.push(Row {
            kind,
            items: vec![index],
            start: self.start.take(),
            work: None,
        });
    }

    fn work(&mut self, index: usize) {
        if self.start.is_none()
            && let Some(last) = self.rows.last_mut()
            && last.kind == Display::Work
        {
            last.items.push(index);
        } else {
            self.push(Display::Work, index);
        }
    }

    fn file(&mut self, index: usize, key: &(String, String)) {
        if let Some(&row) = self.files.get(key) {
            self.rows[row].items.push(index);
        } else {
            self.files.insert(key.clone(), self.rows.len());
            self.push(Display::File, index);
        }
    }

    fn turn(&mut self, first: usize, items: &[Item], live: bool) {
        self.start = Some(first);
        let answer = items.iter().rposition(|i| i.kind == Kind::Text && !i.empty);
        let mut files = Vec::new();
        let mut questions = Vec::new();
        let mut notices = Vec::new();
        for (offset, item) in items.iter().enumerate() {
            let index = first + offset;
            match item.kind {
                Kind::Person => self.push(Display::Item, index),
                Kind::Text if live && (item.live || offset + 1 == items.len()) => {
                    self.push(Display::Item, index);
                }
                Kind::Text if !live && Some(offset) == answer => {}
                Kind::Reasoning | Kind::Text if item.empty => {}
                Kind::Reasoning if live && item.live => self.push(Display::Item, index),
                Kind::Tool if let Some(key) = &item.file => {
                    if live {
                        self.file(index, key);
                    } else {
                        files.push((index, key));
                    }
                }
                Kind::Question if !item.answered => {
                    if live {
                        self.push(Display::Item, index);
                    } else {
                        questions.push(index);
                    }
                }
                Kind::Notice if live => self.push(Display::Item, index),
                Kind::Notice => notices.push(index),
                _ => self.work(index),
            }
        }
        if live {
            return;
        }
        if let Some(offset) = answer {
            self.push(Display::Item, first + offset);
        }
        let has_files = !files.is_empty();
        for (index, key) in files {
            self.file(index, key);
        }
        if has_files
            && let Some(offset) = answer
            && !items[offset].live
        {
            self.push(Display::Footer, first + offset);
        }
        for index in questions.into_iter().chain(notices) {
            self.push(Display::Item, index);
        }
    }
}

pub fn plan(thread: &Thread) -> Vec<Row> {
    let items = &thread.items;
    let mut conversation = Conversation::default();
    let mut start = 0;
    while let Some(first) = items.get(start) {
        let mut end = start + 1;
        if first.kind != Kind::Person {
            while let Some(next) = items.get(end)
                && next.kind != Kind::Person
                && next.turn == first.turn
                && next.computer == first.computer
            {
                end += 1;
            }
        }
        let live = thread.turn.as_ref() == Some(&first.turn);
        conversation.turn(start, &items[start..end], live);
        start = end;
    }
    for row in &mut conversation.rows {
        if row.kind == Display::Work {
            row.work = Some(Box::new(Work::summarize(&row.items, items)));
        }
    }
    conversation.rows
}
