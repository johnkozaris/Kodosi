//! Working with the windows of a computer: what an agent asks, and what the people who watch see of
//! it.

use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};

use crate::text::Text;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
pub(crate) use host::{Desktop, Session, Viewer};

const MOST_WORDS: usize = 512;
const MOST_REFERENCE: usize = 96;
/// The size of a window in the places of a mark.
const FULL: u32 = 10_000;

/// What came of something with a window, or why it did not happen. Agents and apps read these words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum DesktopCode {
    Idle,
    Active,
    Switch,
    Observed,
    Pointed,
    Verified,
    Unchanged,
    NotObserved,
    Sent,
    Interrupted,
    Obstructed,
    Released,
    Stopped,
    Busy,
    UserBusy,
    Paused,
    Refused,
    StaleView,
    OutcomeUnknown,
    NoWindow,
    WindowNotFound,
    AmbiguousWindow,
    WindowIdentityUnavailable,
    TargetGone,
    Offline,
    SharingOff,
    Unsupported,
    PermissionRequired,
    RecordingRequired,
    AccessibilityRequired,
    Locked,
    Asleep,
    AnotherAccount,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesktopReply {
    Failed {
        code: DesktopCode,
        message: Option<String>,
    },
    Spaces {
        computer: Option<DesktopComputer>,
        computers: Vec<DesktopComputer>,
    },
    Windows {
        computer: Option<DesktopComputer>,
        windows: Vec<DesktopWindow>,
    },
    Status {
        state: DesktopCode,
        result: Option<DesktopCode>,
    },
    Observed {
        observation: ::desktop::Observation,
    },
    Applied {
        delivery: String,
        effect: ::desktop::Effect,
        observation: Option<::desktop::Observation>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum DesktopTool {
    Spaces {},
    Windows {
        #[check(words(MOST_WORDS))]
        computer: Option<String>,
        #[check(words(MOST_WORDS))]
        find: Option<String>,
    },
    Focus {
        #[check(words(MOST_WORDS))]
        window: String,
        #[check(words(MOST_WORDS))]
        find: Option<String>,
        #[check(words(MOST_WORDS))]
        computer: Option<String>,
    },
    Status {},
    WaitResume {},
    Use {
        #[check(that(does_something, "Invalid desktop request."))]
        action: ::desktop::Operation,
    },
    Release {},
}

fn does_something(action: &::desktop::Operation) -> bool {
    action.valid() && !matches!(action, ::desktop::Operation::Stop {})
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(
    tag = "do",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum DesktopIntent {
    State {},
    LiveReady {},
    LiveWindow {
        #[check(not_zero)]
        pid: u32,
        #[check(not_zero)]
        window: u32,
    },
    LiveStart {
        #[check(id)]
        run: String,
        #[check(not_zero)]
        generation: u64,
    },
    LiveRead {
        #[check(id)]
        run: String,
        #[check(not_zero)]
        generation: u64,
        #[check(words(MOST_WORDS))]
        words: Option<String>,
        #[check(each_one, that(|control| control.is_none() || words.is_some(), "say what to do"))]
        previous: Option<LiveControl>,
    },
    LiveChoose {
        #[check(id)]
        run: String,
        #[check(not_zero)]
        generation: u64,
        #[check(words(MOST_REFERENCE))]
        basis: String,
    },
    LiveAct {
        #[check(id)]
        run: String,
        #[check(not_zero)]
        generation: u64,
        #[check(words(MOST_REFERENCE))]
        reference: String,
    },
    Resume {
        #[check(id)]
        run: String,
        #[check(not_zero)]
        generation: u64,
    },
    Stop {
        #[check(id)]
        run: String,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DesktopPhase {
    #[default]
    Idle,
    Starting,
    Agent,
    Live,
    Pausing,
    Human,
    Paused,
    Stopping,
}

impl DesktopPhase {
    /// There is a picture of the window.
    const fn has_picture(self) -> bool {
        !matches!(self, Self::Idle | Self::Starting | Self::Stopping)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopWindow {
    #[serde(rename = "ref")]
    pub key: String,
    pub app: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(deny_unknown_fields)]
pub struct DesktopComputer {
    #[check(words(MOST_WORDS))]
    pub device: String,
    #[check(words(MOST_WORDS))]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(deny_unknown_fields)]
pub struct LiveControl {
    #[check(words(MOST_REFERENCE))]
    pub reference: String,
    #[check(words(160))]
    pub label: String,
    pub kind: LiveKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum LiveKind {
    Button,
    Toggle,
    Field,
    Scroll,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum DesktopActivity {
    Inspect,
    Point,
    Click,
    Set,
    Type,
    Press,
    Scroll,
    Drag,
    Wait,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopMarker {
    #[check(that(|x| x.saturating_add(self.width) <= FULL, "a mark lies in its window"))]
    pub x: u32,
    #[check(that(|y| y.saturating_add(self.height) <= FULL, "a mark lies in its window"))]
    pub y: u32,
    pub width: u32,
    pub height: u32,
    #[check(that(|action| action.has_a_place(), "this action has no mark"))]
    pub action: DesktopActivity,
    pub step: u32,
    #[check(words(MOST_WORDS))]
    pub note: Option<String>,
    pub verified: bool,
}

/// What a device shows of a window that an agent uses. Another computer gives it as it is checked
/// here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DesktopState {
    pub phase: DesktopPhase,
    #[check(id)]
    pub run: Option<String>,
    pub revision: Option<u64>,
    pub generation: u64,
    #[check(bounded(1100))]
    pub window: Option<String>,
    pub mine: bool,
    #[check(that(|next| self.may_give(*next), "input belongs to this generation or the next"))]
    pub input_generation: Option<u64>,
    pub can_resume: bool,
    /// Its computer shares its screen.
    pub watchable: bool,
    /// A person at another device can look at the window now. The device that shows it says that itself.
    #[check(that(|can| !can, "only the device that shows it says that"))]
    pub can_watch: bool,
    #[check(at_most(crate::limits::TERMINAL_VIEWERS_MOST + 1), words(MOST_WORDS))]
    pub watching: Vec<String>,
    #[check(words(MOST_WORDS))]
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[check]
    pub computer: Option<DesktopComputer>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub decisions: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[check(at_most(64), each_one)]
    pub controls: Vec<LiveControl>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[check(words(MOST_WORDS))]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[check(words(MOST_REFERENCE))]
    pub choice: Option<String>,
    pub activity: Option<DesktopActivity>,
    #[check]
    pub marker: Option<DesktopMarker>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[check(that(Option::is_none, "a window number stays on its computer"))]
    pub local_window: Option<u32>,
    pub result: Option<DesktopCode>,
    /// How it reads. The device that shows it says that itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(that(Option::is_none, "only the device that shows it has words for it"))]
    pub words: Option<Text>,
}

impl DesktopState {
    /// As an app gets it: with words, and with what a person can do.
    pub(crate) fn shown(self) -> Self {
        Self {
            can_watch: self.watchable && self.run.is_some() && self.phase.has_picture(),
            words: self.says(),
            ..self
        }
    }

    /// As it stands in the list of sessions: without what answers one question only.
    pub(crate) fn listed(self) -> Self {
        Self {
            decisions: false,
            controls: Vec::new(),
            target: None,
            choice: None,
            ..self.shown()
        }
    }

    /// How it reads. None when there is only the agent to name that controls the window.
    fn says(&self) -> Option<Text> {
        Some(match self.phase {
            DesktopPhase::Human | DesktopPhase::Live => match &self.driver {
                _ if self.mine => text!("You"),
                Some(driver) => Text::verbatim(driver.as_str()),
                None => text!("Another device"),
            },
            DesktopPhase::Paused => match self.result {
                Some(DesktopCode::Obstructed) => {
                    text!("Something covers the window. Try again.")
                }
                _ => text!("Paused"),
            },
            DesktopPhase::Agent => {
                let came_of = self.result.and_then(DesktopCode::says);
                return came_of.or_else(|| Some(self.activity?.says()));
            }
            _ => text!("Checking…"),
        })
    }

    fn may_give(&self, input: Option<u64>) -> bool {
        let next = self.generation.checked_add(1);
        input.is_none_or(|input| input > 0 && (input == self.generation || Some(input) == next))
    }
}

impl DesktopCode {
    /// What came of a step of an agent.
    fn says(self) -> Option<Text> {
        Some(match self {
            Self::Verified => text!("Verified"),
            Self::Unchanged => text!("Already set"),
            Self::Observed => text!("Window read"),
            Self::Sent => text!("Input sent"),
            Self::NotObserved | Self::OutcomeUnknown | Self::StaleView => text!("Not confirmed"),
            _ => return None,
        })
    }
}

impl DesktopActivity {
    const fn has_a_place(self) -> bool {
        !matches!(self, Self::Inspect | Self::Wait)
    }

    fn says(self) -> Text {
        match self {
            Self::Inspect => text!("Reading"),
            Self::Point => text!("Pointing"),
            Self::Click => text!("Clicking"),
            Self::Type => text!("Typing"),
            Self::Scroll => text!("Scrolling"),
            Self::Drag => text!("Dragging"),
            Self::Set | Self::Press => text!("Working"),
            Self::Wait => text!("Checking…"),
        }
    }
}
