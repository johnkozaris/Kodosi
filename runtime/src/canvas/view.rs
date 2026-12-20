//! One device's view of one canvas.
//!
//! The host says what a canvas holds. A view keeps what one person chose there and what they
//! have seen, and answers what to draw: the thing in front, the kinds that are open and what
//! is new. An app keeps one view for each session and takes every press through [`step`].
//!
//! Tabs run from the last file to the first.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{BROWSER_PIPE, CanvasOpen, SCREEN_PIPE};
use crate::{
    links::{is_hidden, written_out},
    text::{Arg, language},
};

const MOST_QUOTED: usize = 600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Files,
    Browser,
    Screen,
}

impl Kind {
    const ALL: [Self; 3] = [Self::Files, Self::Browser, Self::Screen];

    fn of(key: &str) -> Self {
        match key {
            BROWSER_PIPE => Self::Browser,
            SCREEN_PIPE => Self::Screen,
            _ => Self::Files,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub key: String,
    pub changed: u64,
}

/// What the host holds, as far as a view reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Held {
    pub files: Vec<File>,
    /// When the browser last changed.
    pub browser: Option<u64>,
    pub screen: bool,
    /// The last thing the host asked every device to show.
    pub open: Option<CanvasOpen>,
    /// The last thing that changed on its own.
    pub change: Option<CanvasOpen>,
}

impl Held {
    /// When a thing last changed. Nothing when the canvas does not hold it.
    fn changed(&self, key: &str) -> Option<u64> {
        match Kind::of(key) {
            Kind::Files => self
                .files
                .iter()
                .find(|file| file.key == key)
                .map(|file| file.changed),
            kind => self.kind_changed(kind),
        }
    }

    fn kind_changed(&self, kind: Kind) -> Option<u64> {
        match kind {
            Kind::Files => self.files.iter().map(|file| file.changed).max(),
            Kind::Browser => self.browser,
            Kind::Screen => self.screen.then_some(0),
        }
    }

    fn things(&self) -> impl Iterator<Item = (&str, u64)> {
        let files = self
            .files
            .iter()
            .map(|file| (file.key.as_str(), file.changed));
        files
            .chain(self.browser.map(|changed| (BROWSER_PIPE, changed)))
            .chain(self.screen.then_some((SCREEN_PIPE, 0)))
    }

    /// The thing of these kinds that changed last. The first one wins a tie.
    fn newest(&self, kinds: &[Kind]) -> Option<&str> {
        self.things()
            .filter(|(key, _)| kinds.contains(&Kind::of(key)))
            .reduce(|newest, next| if next.1 > newest.1 { next } else { newest })
            .map(|(key, _)| key)
    }

    /// The tab that takes the place of a file that left: the next one, or else the one before.
    fn beside(&self, gone: &str, left: &Self) -> Option<String> {
        let place = self.files.iter().position(|file| file.key == gone)?;
        let stays = |file: &&File| left.changed(&file.key).is_some();
        let next = self.files[..place].iter().rev().find(stays);
        next.or_else(|| self.files[place + 1..].iter().find(stays))
            .map(|file| file.key.clone())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct View {
    held: Held,
    picked: Option<String>,
    last_file: Option<String>,
    /// The kinds the person closed, each with when it had last changed. A change opens it again.
    closed: BTreeMap<Kind, u64>,
    /// When each thing had last changed as the person saw it.
    seen: BTreeMap<String, u64>,
    /// Set once the host's side is known: nothing that had changed by then is new.
    since: Option<u64>,
    /// The last show and the last change this device followed.
    opened: u64,
    noticed: u64,
    shelf: bool,
    /// The person closed the canvas. Only a show opens it again, not a change.
    shut: bool,
    /// A browser or a screen the person asked for that the host has not started yet.
    opening: Option<Kind>,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Action {
    /// What the host holds now. `started` is when this app started, given for a session on
    /// this computer. Another computer's clock is not ours, so its marks count from the first
    /// ones seen, once the session is connected or has a canvas.
    Observe {
        canvas: Option<Held>,
        started: Option<u64>,
        connected: bool,
    },
    Pick {
        key: String,
    },
    Show {
        kind: Kind,
    },
    /// The person opens the canvas. It shows what it showed, or the newest thing.
    Open,
    /// Brings one thing to the front, whatever was closed.
    Reveal {
        key: String,
    },
    Close {
        kind: Kind,
    },
    /// The person closes the canvas.
    Shut,
    Saw {
        key: String,
    },
    Shelf {
        shown: bool,
    },
    /// The person asked the host for a kind it does not have yet. Nothing ends the wait.
    Expect {
        kind: Option<Kind>,
    },
    /// Takes what the host announced since the last follow. `open` says the canvas is on
    /// screen. `opens` says this app opens it by itself.
    Follow {
        open: bool,
        opens: bool,
    },
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Drawn {
    pub current: Option<String>,
    pub kinds: Vec<Kind>,
    pub new: Vec<String>,
    pub shelf: bool,
    pub opening: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub view: View,
    pub drawn: Drawn,
    /// A follow brought something to the front: the app shows the canvas.
    pub revealed: bool,
    /// A follow left this for the person to open.
    pub arrived: Option<String>,
}

pub fn step(mut view: View, action: Action) -> Step {
    let (mut revealed, mut arrived) = (false, None);
    match action {
        Action::Observe {
            canvas,
            started,
            connected,
        } => view.observe(canvas, started, connected),
        Action::Pick { key } => view.pick(key),
        Action::Show { kind } => view.show(kind),
        Action::Open => view.open(),
        Action::Reveal { key } => view.reveal(key),
        Action::Close { kind } => view.close(kind),
        Action::Shut => view.shut = true,
        Action::Saw { key } => view.saw(key),
        Action::Shelf { shown } => view.shelf = shown,
        Action::Expect { kind } => view.expect(kind),
        Action::Follow { open, opens } => (revealed, arrived) = view.follow(open, opens),
    }
    Step {
        drawn: view.drawn(),
        view,
        revealed,
        arrived,
    }
}

impl View {
    fn drawn(&self) -> Drawn {
        let kinds = self.kinds();
        let picked = self
            .picked
            .as_deref()
            .filter(|key| self.held.changed(key).is_some() && kinds.contains(&Kind::of(key)));
        Drawn {
            current: picked
                .or_else(|| self.held.newest(&kinds))
                .map(str::to_owned),
            new: self
                .held
                .things()
                .filter(|(key, changed)| self.is_new(key, *changed))
                .map(|(key, _)| key.to_owned())
                .collect(),
            kinds,
            shelf: self.shelf,
            opening: self.opening.is_some(),
        }
    }

    /// The kinds the canvas has that the person did not close, or that changed since.
    fn kinds(&self) -> Vec<Kind> {
        let open = |kind: &Kind| {
            self.held
                .kind_changed(*kind)
                .is_some_and(|changed| self.closed.get(kind).is_none_or(|closed| changed > *closed))
        };
        Kind::ALL.into_iter().filter(open).collect()
    }

    fn is_new(&self, key: &str, changed: u64) -> bool {
        changed > self.seen.get(key).copied().or(self.since).unwrap_or(0)
    }

    fn observe(&mut self, canvas: Option<Held>, started: Option<u64>, connected: bool) {
        let known = started.is_some() || connected || canvas.is_some();
        let before = std::mem::replace(&mut self.held, canvas.unwrap_or_default());
        let held = &self.held;
        if self.since.is_none() && known {
            let at = |mark: &Option<CanvasOpen>| mark.as_ref().map_or(0, |mark| mark.at);
            self.since = Some(held.things().map(|(_, changed)| changed).max().unwrap_or(0));
            self.opened = started.unwrap_or_else(|| at(&held.open));
            self.noticed = started.unwrap_or_else(|| at(&held.change));
        }
        self.seen.retain(|key, _| held.changed(key).is_some());
        if let Some(kind) = self.opening
            && held.kind_changed(kind).is_some()
        {
            self.opening = None;
            self.show(kind);
        }
        if let Some(gone) = self.picked.take_if(|key| self.held.changed(key).is_none()) {
            self.picked = before.beside(&gone, &self.held);
            if self.picked.is_some() {
                self.last_file.clone_from(&self.picked);
            }
        }
    }

    fn pick(&mut self, key: String) {
        if Kind::of(&key) == Kind::Files {
            self.last_file = Some(key.clone());
            self.shelf = false;
        }
        self.picked = Some(key);
    }

    fn show(&mut self, kind: Kind) {
        self.settle();
        self.shut = false;
        self.closed.remove(&kind);
        self.picked = match kind {
            Kind::Browser => Some(BROWSER_PIPE.to_owned()),
            Kind::Screen => Some(SCREEN_PIPE.to_owned()),
            Kind::Files => self
                .last_file
                .as_deref()
                .filter(|key| self.held.changed(key).is_some())
                .or_else(|| self.held.newest(&[Kind::Files]))
                .map(str::to_owned),
        };
    }

    fn open(&mut self) {
        self.shut = false;
        if self.kinds().is_empty()
            && let Some(kind) = self.held.newest(&Kind::ALL).map(Kind::of)
        {
            self.show(kind);
        }
    }

    fn reveal(&mut self, key: String) {
        self.settle();
        self.shut = false;
        self.closed.remove(&Kind::of(&key));
        self.pick(key);
    }

    fn close(&mut self, kind: Kind) {
        let Some(changed) = self.held.kind_changed(kind) else {
            return;
        };
        self.settle();
        self.closed.insert(kind, changed);
        self.picked.take_if(|key| Kind::of(key) == kind);
        if kind == Kind::Files {
            self.shelf = false;
        }
    }

    fn saw(&mut self, key: String) {
        let Some(changed) = self.held.changed(&key) else {
            return;
        };
        if self.picked.is_none() {
            self.picked = Some(key.clone());
        }
        if self.is_new(&key, changed) {
            self.seen.insert(key, changed);
        }
    }

    fn expect(&mut self, kind: Option<Kind>) {
        self.opening = kind;
        if let Some(kind) = kind {
            self.shut = false;
            self.closed.remove(&kind);
        }
    }

    /// A press is the person's choice, so what the host announced before it is not followed.
    fn settle(&mut self) {
        let at = |mark: &Option<CanvasOpen>| mark.as_ref().map_or(0, |mark| mark.at);
        self.opened = self.opened.max(at(&self.held.open));
        self.noticed = self.noticed.max(at(&self.held.change));
    }

    fn follow(&mut self, mut open: bool, opens: bool) -> (bool, Option<String>) {
        let show = self.held.open.clone().filter(|mark| mark.at > self.opened);
        let change = self
            .held
            .change
            .clone()
            .filter(|mark| mark.at > self.noticed);
        let mut news: Vec<_> = show.map(|mark| (mark, true)).into_iter().collect();
        news.extend(change.map(|mark| (mark, false)));
        news.sort_by_key(|(mark, _)| mark.at);
        let (mut revealed, mut arrived) = (false, None);
        for (mark, shown) in news {
            if shown {
                self.opened = mark.at;
            } else {
                self.noticed = mark.at;
            }
            if self.held.changed(&mark.key).is_none() {
                continue;
            }
            if shown {
                self.shut = false;
            } else if open || self.shut {
                continue;
            }
            if open || opens {
                self.reveal(mark.key);
                (open, revealed) = (true, true);
            } else {
                arrived = Some(mark.key);
            }
        }
        (revealed, arrived)
    }
}

/// The start of a question about a thing on the canvas, as an app writes it for an agent. The
/// agent may read it in a terminal, so it is one line with nothing hidden in it: a hidden
/// character of the place is written out, and one in the quoted words becomes a space.
pub fn question(key: &str, address: &str, words: &str) -> String {
    let place = match Kind::of(key) {
        Kind::Files => Arg::from(written_out(key)),
        Kind::Browser if !address.is_empty() => Arg::from(written_out(address)),
        Kind::Browser => Arg::from(crate::text!("the shared browser")),
        Kind::Screen => Arg::from(crate::text!("the screen of this computer")),
    };
    let shown: String = words
        .chars()
        .map(|letter| if is_hidden(letter) { ' ' } else { letter })
        .collect();
    let line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let quoted: String = line.chars().take(MOST_QUOTED).collect();
    let question = if quoted.is_empty() {
        crate::text!("About {place}: ", place = place)
    } else {
        crate::text!(
            "About {place}: \"{words}\" ",
            place = place,
            words = quoted.trim_end(),
        )
    };
    question.in_language(language())
}

#[cfg(test)]
mod tests;
