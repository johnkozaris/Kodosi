//! The screen of a computer, which the person at it can share with their other devices. A session
//! shows it on its canvas, and agents use its windows.

#[cfg(feature = "host")]
mod host;

use serde::{Deserialize, Serialize};

#[cfg(feature = "host")]
pub(crate) use host::{ScreenHost, ScreenState};

/// Whether other devices may see the screen of this computer, and whether they can.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SharedScreen {
    pub allowed: bool,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<ScreenAccess>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScreenAccess {
    pub screen: bool,
    pub input: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ScreenShown {
    Screen,
    Window { words: String },
}
