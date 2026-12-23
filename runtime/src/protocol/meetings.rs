//! The transcript of a call.

use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};

use crate::agents::Agent;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MeetingTarget {
    #[check(id)]
    pub session_id: String,
    #[check(id)]
    pub incarnation_id: String,
    pub agent: Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum MeetingAction {
    Sources,
    Start {
        #[check(source)]
        source: String,
        notes: bool,
        #[serde(rename = "everyoneKnows")]
        #[check(that(|known| *known, "Confirm that everyone knows about the transcript."))]
        everyone_knows: bool,
    },
    Status,
    Stop,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, specta::Type, Checked)]
#[serde(tag = "state", rename_all = "camelCase", deny_unknown_fields)]
pub enum MeetingReport {
    Sources {
        #[check(at_most(256), source)]
        apps: Vec<String>,
    },
    Off,
    Preparing,
    Recording {
        #[check(source)]
        source: String,
        #[check(path("transcript"))]
        file: String,
    },
    Stopping,
    Failed {
        #[check(text(4096))]
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Meeting {
    pub call: String,
    pub since: i64,
    pub source: String,
    pub file: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ListenSide {
    You,
    Others,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListenWord {
    pub text: String,
    pub start: u32,
    pub end: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<u8>,
}
