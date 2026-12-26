//! How Dosi is, in one small value that every app draws: the face, the line beside it and the mark.

use serde::{Deserialize, Serialize};

use super::{Chat, DosiBody, DosiComputer, DosiItem, DosiTone, conversation::Conversation};
use crate::{deeds::Deed, text::Text};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiState {
    Idle,
    Working,
    Stopping,
    Connecting,
    Unavailable,
    Off,
}

/// What Dosi's face shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DosiMood {
    Off,
    Resting,
    /// A question waits for the person.
    Asking,
    /// Dosi could not do what the person wanted.
    Stuck,
    Stopping,
    Thinking,
    Talking,
    Reading,
    Working,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DosiStatus {
    pub state: DosiState,
    /// The turn that runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// The other computer on which Dosi works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_on: Option<String>,
    /// Dosi works on this computer. Quitting Kodosi here would stop it.
    #[serde(default)]
    pub works_here: bool,
    pub mood: DosiMood,
    /// A few words for the place beside Dosi's face or name.
    pub line: Text,
    /// Dosi works, and nothing of what it says or does shows yet.
    pub pending: bool,
    /// How many questions wait for the person.
    pub questions: u32,
    /// What the person asked for on this device is there, and they did not look yet.
    pub news: bool,
    /// Whether a message can go to Dosi now.
    pub takes_messages: bool,
    /// The computer on which Dosi answers this phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub computer: Option<DosiComputer>,
}

/// What Dosi works on.
#[derive(Default)]
pub(super) struct Work<'a> {
    pub turn: Option<&'a str>,
    /// The other computer that does it.
    pub computer: Option<&'a str>,
    /// The newest thing that is not finished.
    pub step: Option<&'a DosiItem>,
}

/// Whether Dosi only looks at something.
const fn reads(action: Deed) -> bool {
    matches!(
        action,
        Deed::Look | Deed::Read | Deed::Wait | Deed::Search | Deed::Fetch
    )
}

impl Chat {
    /// How Dosi is for a device that only talks with it.
    #[cfg(feature = "phone")]
    pub(crate) fn status(&self) -> DosiStatus {
        self.status_in(self.state(), &self.work_elsewhere())
    }

    pub(super) fn status_in(&self, state: DosiState, work: &Work<'_>) -> DosiStatus {
        let conversation = self.conversation();
        let questions = conversation.map_or(0, Conversation::open_questions);
        let last = conversation.and_then(Conversation::last);
        let last = last.map(|item| &item.body);
        let stuck =
            matches!(last, Some(DosiBody::Notice { tone, .. }) if *tone != DosiTone::Stopped);
        let answered = matches!(
            last,
            Some(DosiBody::Text { .. } | DosiBody::Reasoning { .. } | DosiBody::Tool { .. })
        );
        let rests = state == DosiState::Idle && questions == 0 && self.waiting().next().is_none();
        let news = rests && (answered || stuck) && self.awaited();
        let mood = match state {
            DosiState::Off | DosiState::Unavailable => DosiMood::Off,
            DosiState::Connecting => DosiMood::Resting,
            DosiState::Stopping => DosiMood::Stopping,
            DosiState::Idle if questions > 0 => DosiMood::Asking,
            DosiState::Idle if stuck => DosiMood::Stuck,
            DosiState::Idle => DosiMood::Resting,
            DosiState::Working => match work.step.map(|step| &step.body) {
                Some(DosiBody::Text { .. }) => DosiMood::Talking,
                Some(DosiBody::Tool { action, .. }) if reads(*action) => DosiMood::Reading,
                Some(DosiBody::Tool { .. }) => DosiMood::Working,
                None if questions > 0 => DosiMood::Asking,
                _ => DosiMood::Thinking,
            },
        };
        let line = match (state, work.computer) {
            (DosiState::Unavailable, _) => text!("Set up Dosi"),
            (DosiState::Connecting, _) => text!("Connecting"),
            (DosiState::Stopping, _) => text!("Stopping"),
            (DosiState::Working, Some(computer)) => {
                text!("Working on {computer}", computer = computer)
            }
            (DosiState::Working, None) => text!("Working"),
            _ if questions > 0 => text!("A question"),
            _ if news && stuck => text!("No answer"),
            _ if news => text!("Answered"),
            _ => text!("Ask Dosi"),
        };
        DosiStatus {
            state,
            turn: work.turn.map(str::to_owned),
            working_on: work.computer.map(str::to_owned),
            works_here: cfg!(feature = "host")
                && matches!(state, DosiState::Working | DosiState::Stopping)
                && work.computer.is_none(),
            mood,
            line,
            pending: state == DosiState::Working && work.step.is_none() && questions == 0,
            questions: u32::try_from(questions).unwrap_or(u32::MAX),
            news,
            takes_messages: self.is_on() && self.book_user().is_some() && self.ready(),
            computer: None,
        }
    }
}
