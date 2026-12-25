//! What a talk says by itself: while Dosi thinks and works, of the person's sessions, and when it ends.

use super::News;
use crate::{
    deeds::{Deed, DeedTarget},
    dosi::DosiTarget,
};

const THINKING: [&str; 3] = ["Let me think.", "Let me see.", "One moment."];

pub(super) const NOT_SENT: &str = "Sorry, that did not reach your computer.";

pub(super) const UNREACHED: [&str; 2] = [
    "I can't reach your computer. I keep trying.",
    "I still can't reach your computer.",
];

pub(super) const IN_THE_CHAT: &str = "The answer is in the chat.";

pub(super) const FAREWELL: &str = "Goodbye.";

pub(super) fn session(name: &str, news: News) -> String {
    match news {
        News::Waits => format!("The session {name} waits for you."),
        News::Done => format!("The session {name} is done."),
        News::Failed => format!("The session {name} failed."),
    }
}

#[derive(Debug, Default)]
pub(super) struct Fillers {
    next: usize,
}

impl Fillers {
    pub(super) const fn take(&mut self) -> &'static str {
        let line = THINKING[self.next % THINKING.len()];
        self.next = self.next.wrapping_add(1);
        line
    }
}

/// What Dosi does now, from a step of its work.
pub(super) fn step(action: Deed, target: Option<&DosiTarget>) -> String {
    let kind = target.map(|target| target.kind);
    let name = target.map_or("", |target| target.value.trim());
    let named = match kind {
        Some(DeedTarget::Terminal) if !name.is_empty() => Some(format!("the session {name}")),
        Some(DeedTarget::Project) if !name.is_empty() => Some(format!("the project {name}")),
        Some(DeedTarget::Terminals) => Some("your sessions".to_owned()),
        Some(DeedTarget::Projects) => Some("your projects".to_owned()),
        Some(DeedTarget::Agent) if action == Deed::Look => Some("your agents".to_owned()),
        Some(DeedTarget::Agent) if action == Deed::Start && !name.is_empty() => {
            Some(format!("the agent {name}"))
        }
        _ => None,
    };
    let (phrase, prefix) = spoken(action);
    match prefix.zip(named) {
        Some((prefix, named)) => format!("{prefix} {named}."),
        _ if action == Deed::Read && kind == Some(DeedTarget::File) => "Reading a file.".to_owned(),
        _ => format!("{phrase}."),
    }
}

/// The full phrase, and how it begins when a target follows.
const fn spoken(action: Deed) -> (&'static str, Option<&'static str>) {
    match action {
        Deed::Look => ("Taking a look", Some("Looking at")),
        Deed::Read => ("Reading", Some("Reading")),
        Deed::Type => ("Writing", Some("Writing to")),
        Deed::Press => ("Pressing keys", Some("Pressing keys in")),
        Deed::Start => ("Starting it", Some("Starting")),
        Deed::Interrupt => ("Interrupting it", Some("Interrupting")),
        Deed::Close => ("Closing it", Some("Closing")),
        Deed::Show => ("Showing it", Some("Showing")),
        Deed::Wait => ("Waiting", Some("Waiting for")),
        Deed::Post => ("Posting", Some("Posting in")),
        Deed::Run => ("Running a command", None),
        Deed::Write => ("Writing a file", None),
        Deed::Edit => ("Changing a file", None),
        Deed::Search => ("I'm looking that up", None),
        Deed::Fetch => ("Reading a web page", None),
        Deed::Plan => ("Making a plan", None),
        Deed::Delegate => ("Asking a helper agent", None),
        Deed::Other => ("Working on it", None),
    }
}
