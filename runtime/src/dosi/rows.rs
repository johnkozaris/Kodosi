//! How the conversation with Dosi lies in lines: what was said, the work between it, the files that
//! came out of it, and what still waits for an answer.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{DosiBody, DosiItem, DosiTarget, DosiToolStatus as Status};
use crate::{
    deeds::{self, Deed, DeedTarget as Target},
    protocol::{SessionEntry, SessionKind},
};

const MOST_MARKS: usize = 4;
const MOST_TOUCHED: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiRow {
    pub kind: DosiRowKind,
    /// The items that it holds, by their ID.
    pub items: Vec<String>,
    /// A turn begins here, with this item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<DosiWork>,
    /// Dosi's canvas on the computer of this line. A file that a link names there shows on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<String>,
    /// What the items of this line put on Dosi's canvas and is there now.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub places: Vec<DosiPlace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiRowKind {
    Item,
    Work,
    File,
    /// The keys of an answer that has files below it.
    Footer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiPlace {
    pub item: String,
    /// Dosi's canvas.
    pub session: String,
    pub key: String,
    /// The name of a file. The browser and the screen have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiWork {
    pub failed: u32,
    pub running: bool,
    /// What the steps do together, while one of them runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    pub seconds: u32,
    /// The steps whose signs stand for all of them.
    pub marks: Vec<String>,
    /// The first steps in sessions and projects.
    pub touched: Vec<String>,
    /// The steps that changed files.
    pub edits: Vec<String>,
}

/// The person's own canvas of Dosi on the computer that fits. When two fit, nobody can tell which one it is.
fn canvas(
    canvases: &[SessionEntry],
    fits: impl Fn(&SessionEntry) -> bool,
) -> Option<&SessionEntry> {
    let mut own = canvases
        .iter()
        .filter(|entry| entry.dosi && entry.is_owner && fits(entry));
    own.next().filter(|_| own.next().is_none())
}

/// Where Dosi's canvas shows now what a step put there, on the computer of that step.
fn place(item: &DosiItem, canvases: &[SessionEntry]) -> Option<DosiPlace> {
    let DosiBody::Tool {
        action: Deed::Show,
        target: Some(DosiTarget {
            canvas: Some(target),
            ..
        }),
        status,
        ..
    } = &item.body
    else {
        return None;
    };
    let entry = canvas(canvases, |entry| match &target.device {
        Some(device) => !device.is_empty() && entry.host_device_id.as_ref() == Some(device),
        None => item.computer.is_none() && entry.kind == SessionKind::Local,
    })?;
    let canvas = entry.canvas.as_ref()?;
    let name = match target.key.as_str() {
        "browser" => canvas.browser.is_some().then_some(None),
        "screen" => canvas.screen.is_some().then_some(None),
        key => {
            let mut files = canvas.items.iter().filter(|file| !file.missing);
            let file = files.find(|file| file.key == key && *status == Status::Done);
            file.map(|file| Some(file.name.clone()))
        }
    };
    Some(DosiPlace {
        item: item.id.clone(),
        session: entry.id.clone(),
        key: target.key.clone(),
        name: name?,
    })
}

impl DosiWork {
    fn of(items: &[&DosiItem]) -> Self {
        let mut work = Self::default();
        let steps = || {
            items.iter().filter_map(|item| match &item.body {
                DosiBody::Tool {
                    action,
                    target,
                    status,
                    ..
                } => Some((&item.id, *action, target.as_ref(), *status)),
                _ => None,
            })
        };
        let names = |kind| {
            steps().any(|(_, _, target, _)| {
                target.is_some_and(|target| target.kind == kind && !target.value.is_empty())
            })
        };
        let (names_session, names_project) = (names(Target::Terminal), names(Target::Project));
        let mut seen = HashSet::new();
        for (id, action, target, status) in steps() {
            work.failed += u32::from(status == Status::Failed);
            work.running |= status == Status::Running;
            let Some(DosiTarget { kind, value, .. }) = target else {
                continue;
            };
            let named = !value.is_empty();
            if *kind == Target::File {
                let changed = matches!(action, Deed::Write | Deed::Edit);
                if changed && status == Status::Done && named && seen.insert((kind, value)) {
                    work.edits.push(id.clone());
                }
                continue;
            }
            let touched = matches!(kind, Target::Terminal | Target::Project) && named;
            let mark = match kind {
                Target::Terminals => !names_session,
                Target::Projects => !names_project,
                Target::Agent => named || action == Deed::Look,
                _ => touched,
            };
            if !mark || !seen.insert((kind, value)) {
                continue;
            }
            if work.marks.len() < MOST_MARKS {
                work.marks.push(id.clone());
            }
            if touched && work.touched.len() < MOST_TOUCHED {
                work.touched.push(id.clone());
            }
        }
        if work.running {
            let places = steps().filter_map(|(_, _, target, _)| {
                target.and_then(|target| deeds::place(target.kind, &target.value))
            });
            work.summary = Some(deeds::doing(steps().map(|(_, action, ..)| action), places));
        }
        work.seconds = items
            .iter()
            .filter_map(|item| match item.body {
                DosiBody::Reasoning { seconds, .. } => seconds,
                _ => None,
            })
            .fold(0, u32::saturating_add);
        if work.seconds == 0
            && let (Some(first), Some(last)) = (items.first(), items.last())
        {
            let elapsed = last.at.saturating_sub(first.at);
            work.seconds = u32::try_from(elapsed / 1000).unwrap_or_default();
        }
        work
    }
}

/// A line while it is put together.
struct Line<'a> {
    kind: DosiRowKind,
    items: Vec<&'a DosiItem>,
    start: Option<&'a DosiItem>,
}

#[derive(Default)]
struct Lines<'a> {
    lines: Vec<Line<'a>>,
    /// The line of each file, by its canvas and its key. A file that shows again stays in its line.
    files: HashMap<(&'a str, &'a str), usize>,
    start: Option<&'a DosiItem>,
}

impl<'a> Lines<'a> {
    fn push(&mut self, kind: DosiRowKind, item: &'a DosiItem) {
        self.lines.push(Line {
            kind,
            items: vec![item],
            start: self.start.take(),
        });
    }

    fn work(&mut self, item: &'a DosiItem) {
        match self.lines.last_mut() {
            Some(last) if self.start.is_none() && last.kind == DosiRowKind::Work => {
                last.items.push(item);
            }
            _ => self.push(DosiRowKind::Work, item),
        }
    }

    fn file(&mut self, item: &'a DosiItem, place: &'a DosiPlace) {
        let file = (place.session.as_str(), place.key.as_str());
        if let Some(&line) = self.files.get(&file) {
            self.lines[line].items.push(item);
        } else {
            self.files.insert(file, self.lines.len());
            self.push(DosiRowKind::File, item);
        }
    }

    /// While a turn runs, its items stand in their order. Afterwards the answer stands first, then
    /// its files, and last what still needs the person.
    fn turn(
        &mut self,
        items: &[&'a DosiItem],
        live: bool,
        places: &'a HashMap<&'a str, DosiPlace>,
    ) {
        self.start = items.first().copied();
        let answer = items
            .iter()
            .copied()
            .rfind(|item| matches!(&item.body, DosiBody::Text { text, .. } if !text.is_empty()));
        let is_answer = |item: &DosiItem| answer.is_some_and(|answer| answer.id == item.id);
        let last = items.last().map(|item| &item.id);
        let (mut files, mut questions, mut notices) = (Vec::new(), Vec::new(), Vec::new());
        for &item in items {
            let file = places
                .get(item.id.as_str())
                .filter(|place| place.name.is_some());
            match &item.body {
                DosiBody::Person { .. } => self.push(DosiRowKind::Item, item),
                DosiBody::Text { live: writes, .. }
                    if live && (*writes || last == Some(&item.id)) =>
                {
                    self.push(DosiRowKind::Item, item);
                }
                DosiBody::Text { .. } if !live && is_answer(item) => {}
                DosiBody::Text { text, .. } | DosiBody::Reasoning { text, .. }
                    if text.is_empty() => {}
                DosiBody::Reasoning { live: true, .. } if live => {
                    self.push(DosiRowKind::Item, item);
                }
                DosiBody::Tool { .. } if let Some(place) = file => {
                    if live {
                        self.file(item, place);
                    } else {
                        files.push((item, place));
                    }
                }
                DosiBody::Question { answer: None, .. } => {
                    if live {
                        self.push(DosiRowKind::Item, item);
                    } else {
                        questions.push(item);
                    }
                }
                DosiBody::Notice { .. } if live => self.push(DosiRowKind::Item, item),
                DosiBody::Notice { .. } => notices.push(item),
                _ => self.work(item),
            }
        }
        if live {
            return;
        }
        if let Some(answer) = answer {
            self.push(DosiRowKind::Item, answer);
        }
        let has_files = !files.is_empty();
        for (item, place) in files {
            self.file(item, place);
        }
        if has_files
            && let Some(answer) = answer
            && matches!(answer.body, DosiBody::Text { live: false, .. })
        {
            self.push(DosiRowKind::Footer, answer);
        }
        for item in questions.into_iter().chain(notices) {
            self.push(DosiRowKind::Item, item);
        }
    }
}

/// Lays the conversation out. `running` is the turn that Dosi works on.
pub(crate) fn rows(
    items: &[&DosiItem],
    running: Option<&str>,
    canvases: &[SessionEntry],
) -> Vec<DosiRow> {
    let places = items
        .iter()
        .filter_map(|item| Some((item.id.as_str(), place(item, canvases)?)))
        .collect::<HashMap<_, _>>();
    let together = |first: &&DosiItem, next: &&DosiItem| {
        !matches!(first.body, DosiBody::Person { .. })
            && !matches!(next.body, DosiBody::Person { .. })
            && first.turn == next.turn
            && first.computer == next.computer
    };
    let mut lines = Lines::default();
    for turn in items.chunk_by(together) {
        let live = turn.first().map(|item| item.turn.as_str()) == running;
        lines.turn(turn, live, &places);
    }
    let row = |line: Line<'_>| {
        let held = line.items.iter();
        let computer = line.items.first().and_then(|item| item.computer.as_ref());
        let there = |entry: &SessionEntry| match computer {
            Some(_) => entry.host_name.as_ref() == computer,
            None => entry.kind == SessionKind::Local,
        };
        DosiRow {
            kind: line.kind,
            items: held.clone().map(|item| item.id.clone()).collect(),
            start: line.start.map(|item| item.id.clone()),
            work: (line.kind == DosiRowKind::Work).then(|| DosiWork::of(&line.items)),
            canvas: canvas(canvases, there).map(|entry| entry.id.clone()),
            places: held
                .filter_map(|item| places.get(item.id.as_str()).cloned())
                .collect(),
        }
    };
    lines.lines.into_iter().map(row).collect()
}

#[cfg(all(test, feature = "host"))]
mod tests;
