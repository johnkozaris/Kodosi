//! What a step says, in the same words in every app: "reading notes.md", "asked a helper".
//! The device that shows it translates it, so a step from another computer reads in the
//! person's own language.

use crate::{
    dosi::{
        DosiAction::{self, *},
        DosiBody, DosiItem, DosiTargetKind, DosiToolStatus, DosiWords,
    },
    text::{Arg, Text, language},
};

/// What a step is about, if it says so.
pub(crate) fn place(kind: DosiTargetKind, name: &str) -> Option<Arg> {
    match kind {
        DosiTargetKind::Terminals => Some(text!("the sessions").into()),
        DosiTargetKind::Projects => Some(text!("the projects").into()),
        _ => (!name.is_empty()).then(|| name.into()),
    }
}

impl DosiItem {
    /// The item as an app gets it. The log keeps what happened, not how it reads.
    pub(crate) fn shown(mut self) -> Self {
        if let DosiBody::Tool {
            action,
            target,
            text,
            status,
            words,
            ..
        } = &mut self.body
        {
            let running = *status == DosiToolStatus::Running;
            let place = target.as_ref().and_then(|target| {
                let shown = *action == Show && target.kind == DosiTargetKind::File;
                let name = target.value.rsplit(['/', '\\']).next().filter(|_| shown);
                place(target.kind, name.unwrap_or(&target.value))
            });
            let line = text.as_deref().and_then(|text| text.trim().lines().next());
            let said = said(*action, running, line);
            *words = Some(DosiWords {
                step: match (line, place) {
                    (None, place) => step(*action, running, place),
                    (Some(_), None) => said.clone(),
                    (Some(_), Some(place)) => both((&said).into(), place),
                },
                said,
            });
        }
        self
    }
}

/// A step while it runs or once it is over, with what it is about.
pub(crate) fn step(action: DosiAction, running: bool, what: Option<Arg>) -> Text {
    match (action, running, what) {
        (Look, false, None) => text!("looked at"),
        (Look, false, Some(what)) => text!("looked at {what}", what = what),
        (Look, true, None) => text!("looking at"),
        (Look, true, Some(what)) => text!("looking at {what}", what = what),
        (Read, false, None) => text!("read"),
        (Read, false, Some(what)) => text!("read {what}", what = what),
        (Read, true, None) => text!("reading"),
        (Read, true, Some(what)) => text!("reading {what}", what = what),
        (Type, false, None) => text!("typed in"),
        (Type, false, Some(what)) => text!("typed in {what}", what = what),
        (Type, true, None) => text!("typing in"),
        (Type, true, Some(what)) => text!("typing in {what}", what = what),
        (Press, false, None) => text!("pressed keys in"),
        (Press, false, Some(what)) => text!("pressed keys in {what}", what = what),
        (Press, true, None) => text!("pressing keys in"),
        (Press, true, Some(what)) => text!("pressing keys in {what}", what = what),
        (Start, false, None) => text!("started"),
        (Start, false, Some(what)) => text!("started {what}", what = what),
        (Start, true, None) => text!("starting"),
        (Start, true, Some(what)) => text!("starting {what}", what = what),
        (Interrupt, false, None) => text!("interrupted"),
        (Interrupt, false, Some(what)) => text!("interrupted {what}", what = what),
        (Interrupt, true, None) => text!("interrupting"),
        (Interrupt, true, Some(what)) => text!("interrupting {what}", what = what),
        (Close, false, None) => text!("closed"),
        (Close, false, Some(what)) => text!("closed {what}", what = what),
        (Close, true, None) => text!("closing"),
        (Close, true, Some(what)) => text!("closing {what}", what = what),
        (Show, false, None) => text!("showed"),
        (Show, false, Some(what)) => text!("showed {what}", what = what),
        (Show, true, None) => text!("showing"),
        (Show, true, Some(what)) => text!("showing {what}", what = what),
        (Wait, false, None) => text!("waited for"),
        (Wait, false, Some(what)) => text!("waited for {what}", what = what),
        (Wait, true, None) => text!("waiting for"),
        (Wait, true, Some(what)) => text!("waiting for {what}", what = what),
        (Post, false, None) => text!("posted in"),
        (Post, false, Some(what)) => text!("posted in {what}", what = what),
        (Post, true, None) => text!("posting in"),
        (Post, true, Some(what)) => text!("posting in {what}", what = what),
        (Run, false, None) => text!("ran"),
        (Run, false, Some(what)) => text!("ran {what}", what = what),
        (Run, true, None) => text!("running"),
        (Run, true, Some(what)) => text!("running {what}", what = what),
        (Write, false, None) => text!("wrote"),
        (Write, false, Some(what)) => text!("wrote {what}", what = what),
        (Write, true, None) => text!("writing"),
        (Write, true, Some(what)) => text!("writing {what}", what = what),
        (Edit, false, None) => text!("changed"),
        (Edit, false, Some(what)) => text!("changed {what}", what = what),
        (Edit, true, None) => text!("changing"),
        (Edit, true, Some(what)) => text!("changing {what}", what = what),
        (Search, false, None) => text!("searched for"),
        (Search, false, Some(what)) => text!("searched for {what}", what = what),
        (Search, true, None) => text!("searching for"),
        (Search, true, Some(what)) => text!("searching for {what}", what = what),
        (Fetch, false, None) => text!("fetched"),
        (Fetch, false, Some(what)) => text!("fetched {what}", what = what),
        (Fetch, true, None) => text!("fetching"),
        (Fetch, true, Some(what)) => text!("fetching {what}", what = what),
        (Plan, false, None) => text!("planned"),
        (Plan, false, Some(what)) => text!("planned {what}", what = what),
        (Plan, true, None) => text!("planning"),
        (Plan, true, Some(what)) => text!("planning {what}", what = what),
        (Delegate, false, None) => text!("asked a helper"),
        (Delegate, false, Some(what)) => text!("asked a helper about {what}", what = what),
        (Delegate, true, None) => text!("asking a helper"),
        (Delegate, true, Some(what)) => text!("asking a helper about {what}", what = what),
        (Other, false, None) => text!("used"),
        (Other, false, Some(what)) => text!("used {what}", what = what),
        (Other, true, None) => text!("using"),
        (Other, true, Some(what)) => text!("using {what}", what = what),
    }
}

/// What was typed, pressed or posted. Any other step says what it is about.
fn said(action: DosiAction, running: bool, line: Option<&str>) -> Text {
    match (action, running, line) {
        (Type, false, None) => text!("typed"),
        (Type, false, Some(what)) => text!("typed {what}", what = what),
        (Type, true, None) => text!("typing"),
        (Type, true, Some(what)) => text!("typing {what}", what = what),
        (Press, false, None) => text!("pressed"),
        (Press, false, Some(what)) => text!("pressed {what}", what = what),
        (Press, true, None) => text!("pressing"),
        (Press, true, Some(what)) => text!("pressing {what}", what = what),
        (Post, false, None) => text!("posted"),
        (Post, false, Some(what)) => text!("posted {what}", what = what),
        (Post, true, None) => text!("posting"),
        (Post, true, Some(what)) => text!("posting {what}", what = what),
        _ => step(action, running, line.map(Arg::from)),
    }
}

/// One line for the steps of a running row, such as "reading notes.md, plan.md +2".
pub(crate) fn doing<'a>(
    mut actions: impl Iterator<Item = DosiAction>,
    targets: impl Iterator<Item = &'a (DosiTargetKind, String)>,
) -> String {
    let mut names = Vec::new();
    for name in targets.filter_map(|(kind, name)| place(*kind, name)) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let more = names.len().saturating_sub(2);
    let mut names = names.into_iter();
    let what = match (names.next(), names.next()) {
        (Some(first), Some(second)) => Some(both(first, second).into()),
        (first, _) => first,
    };
    let words = match actions.next() {
        Some(first) if actions.all(|action| action == first) => step(first, true, what),
        _ => match what {
            None => text!("working on"),
            Some(what) => text!("working on {what}", what = what),
        },
    };
    let words = words.in_language(language());
    if more == 0 {
        return words;
    }
    format!("{words} +{more}")
}

/// Two parts of one line, such as what was typed and where.
fn both(first: Arg, second: Arg) -> Text {
    text!("{first}, {second}", first = first, second = second)
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use super::*;
    use crate::{dosi::DosiTarget, text::Language};

    #[test]
    fn a_step_reads_in_the_language_of_the_person_and_names_the_place_once() {
        let item = |action, kind, value: &str, text: Option<&str>| {
            let shown = DosiItem {
                id: String::new(),
                turn: String::new(),
                at: 0,
                body: DosiBody::Tool {
                    action,
                    target: Some(DosiTarget {
                        kind,
                        value: value.into(),
                        canvas: None,
                    }),
                    text: text.map(str::to_owned),
                    status: DosiToolStatus::Done,
                    output: None,
                    words: None,
                },
                computer: None,
            }
            .shown();
            match shown.body {
                DosiBody::Tool {
                    words: Some(words), ..
                } => [words.step, words.said].map(|text| text.in_language(Language::German)),
                _ => unreachable!(),
            }
        };
        assert_eq!(
            item(Type, DosiTargetKind::Terminal, "api", Some("ls\npwd")),
            ["ls eingegeben, api", "ls eingegeben"]
        );
        assert_eq!(
            item(Look, DosiTargetKind::Terminals, "", None)[0],
            "Sessions angesehen"
        );
        assert_eq!(
            item(Show, DosiTargetKind::File, "/tmp/plan.md", None)[0],
            "plan.md gezeigt"
        );
    }
}
