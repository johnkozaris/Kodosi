//! Shared ordering for Dosi's conversation. The viewer keeps the actual messages and
//! resolves file identities against its local canvases. Only metadata crosses the bridge.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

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
pub struct Item {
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

pub fn plan(items: &[Item], busy: bool) -> Vec<Row> {
    // Synced items from another computer can interrupt an active turn.
    let live_turn = items.last().filter(|_| busy).map(|item| &item.turn);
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
        conversation.turn(start, &items[start..end], live_turn == Some(&first.turn));
        start = end;
    }
    conversation.rows
}
