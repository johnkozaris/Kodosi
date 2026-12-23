//! What a talk says by itself: while Dosi thinks and works, of the person's sessions, and when it ends.

use super::News;
use crate::dosi::{DosiAction, DosiTarget, DosiTargetKind};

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
pub(super) fn step(action: DosiAction, target: Option<&DosiTarget>) -> String {
    let kind = target.map(|target| target.kind);
    let name = target.map_or("", |target| target.value.trim());
    let named = match kind {
        Some(DosiTargetKind::Terminal) if !name.is_empty() => Some(format!("the session {name}")),
        Some(DosiTargetKind::Project) if !name.is_empty() => Some(format!("the project {name}")),
        Some(DosiTargetKind::Terminals) => Some("your sessions".to_owned()),
        Some(DosiTargetKind::Projects) => Some("your projects".to_owned()),
        Some(DosiTargetKind::Agent) if action == DosiAction::Look => Some("your agents".to_owned()),
        Some(DosiTargetKind::Agent) if action == DosiAction::Start && !name.is_empty() => {
            Some(format!("the agent {name}"))
        }
        _ => None,
    };
    let (phrase, prefix) = spoken(action);
    match prefix.zip(named) {
        Some((prefix, named)) => format!("{prefix} {named}."),
        _ if action == DosiAction::Read && kind == Some(DosiTargetKind::File) => {
            "Reading a file.".to_owned()
        }
        _ => format!("{phrase}."),
    }
}

/// The full phrase, and how it begins when a target follows.
const fn spoken(action: DosiAction) -> (&'static str, Option<&'static str>) {
    match action {
        DosiAction::Look => ("Taking a look", Some("Looking at")),
        DosiAction::Read => ("Reading", Some("Reading")),
        DosiAction::Type => ("Writing", Some("Writing to")),
        DosiAction::Press => ("Pressing keys", Some("Pressing keys in")),
        DosiAction::Start => ("Starting it", Some("Starting")),
        DosiAction::Interrupt => ("Interrupting it", Some("Interrupting")),
        DosiAction::Close => ("Closing it", Some("Closing")),
        DosiAction::Show => ("Showing it", Some("Showing")),
        DosiAction::Wait => ("Waiting", Some("Waiting for")),
        DosiAction::Post => ("Posting", Some("Posting in")),
        DosiAction::Run => ("Running a command", None),
        DosiAction::Write => ("Writing a file", None),
        DosiAction::Edit => ("Changing a file", None),
        DosiAction::Search => ("I'm looking that up", None),
        DosiAction::Fetch => ("Reading a web page", None),
        DosiAction::Plan => ("Making a plan", None),
        DosiAction::Delegate => ("Asking a helper agent", None),
        DosiAction::Other => ("Working on it", None),
    }
}
