//! What a computer says of its power, and what wakes it.

use kodosi_protocol_derive::Checked;
use serde::{Deserialize, Serialize};

use crate::text::Text;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum KeepAwake {
    #[default]
    Agents,
    Always,
    Never,
}

pub(crate) const WAKE_LINKS_MOST: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum ComputerSystem {
    Mac,
    Windows,
    Linux,
}

#[cfg(feature = "host")]
impl ComputerSystem {
    pub(crate) const fn this() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeMedium {
    Cable,
    Radio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSetting {
    On,
    Off,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeLink {
    #[check(hardware)]
    pub hardware: String,
    pub medium: WakeMedium,
    #[check(ipv4)]
    pub address: String,
    #[check(that(|prefix| (1..=30).contains(prefix), "a network address is not valid"))]
    pub prefix: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(hardware)]
    pub router: Option<String>,
    pub wakes: WakeSetting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeTest {
    #[check(hardware)]
    pub hardware: String,
    pub woke: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type, Checked)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WakeDetails {
    pub system: ComputerSystem,
    #[check(at_most(WAKE_LINKS_MOST), each_one)]
    pub links: Vec<WakeLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check(ipv4)]
    pub public: Option<String>,
    #[serde(default)]
    pub fast_startup: bool,
    #[serde(default)]
    pub standby: bool,
    #[serde(default)]
    pub keep_awake: KeepAwake,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[check]
    pub tested: Option<WakeTest>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeSignal {
    Sent,
    Elsewhere,
    CheckLocalNetwork,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum PowerBusy {
    Waking,
    Testing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum WakeProof {
    Tested,
    Untested,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Away {
    Asleep,
    Offline,
}

/// One computer of the person, as the apps list it: this one first, if it is a computer, then every other
/// device that is online as a computer or that has said how it wakes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputerPower {
    /// Empty for this computer while nobody is signed in.
    pub device_id: String,
    /// Its name.
    pub label: Text,
    /// This device.
    pub here: bool,
    /// It can be reached now.
    pub online: bool,
    /// A session can start on it from this device now.
    pub can_start: bool,
    /// It can be put to sleep from this device now.
    pub can_sleep: bool,
    /// What it is and whether it is away, in a few words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Text>,
    /// Not known until the computer has said what it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<ComputerSystem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub away: Option<Away>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wakes: Option<WakeProof>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Text>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub check_local_network: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_warning: Option<Text>,
    pub can_wake: bool,
    pub can_test: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub busy: Option<PowerBusy>,
    /// Not known until the computer has said how it sleeps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<KeepAwake>,
}

impl ComputerPower {
    /// A computer of which nothing but its name is known.
    pub(crate) const fn named(device_id: String, label: Text) -> Self {
        Self {
            device_id,
            label,
            here: false,
            online: false,
            can_start: false,
            can_sleep: false,
            kind: None,
            system: None,
            away: None,
            wakes: None,
            note: None,
            problem: None,
            check_local_network: false,
            sleep_warning: None,
            can_wake: false,
            can_test: false,
            busy: None,
            keep_awake: None,
        }
    }
}
