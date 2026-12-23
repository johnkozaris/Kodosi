use serde::{Deserialize, Serialize};
use stream::{
    Size, Viewing,
    viewer::{self, Receipt},
};

use super::{Pointer, State};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ToWindow {
    Watch {
        size: Size,
        #[serde(flatten)]
        viewing: Viewing,
        #[serde(default)]
        opened: bool,
        #[serde(default)]
        layer: bool,
        #[serde(default)]
        chooser: Option<String>,
    },
    Listen {
        selection: u32,
        stream: Option<u32>,
    },
    Size {
        size: Size,
    },
    Input {
        input: Input,
    },
    #[serde(untagged)]
    Receipt(Receipt),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub(crate) enum Input {
    Device(viewer::Input),
    Browser(Act),
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum Act {
    CancelInput,
    Open {
        address: String,
    },
    Back,
    Forward,
    Reload,
    Tab {
        id: String,
    },
    NewTab,
    CloseTab {
        id: String,
    },
    Choose {
        menu: u32,
        #[serde(default)]
        choice: Option<u32>,
    },
    Paste {
        menu: u32,
        text: String,
    },
    Dialog {
        id: String,
        accept: bool,
        #[serde(default)]
        text: Option<String>,
    },
    Files {
        chooser: String,
        paths: Vec<String>,
    },
    Adblock {
        enabled: bool,
        #[serde(default)]
        site: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Motion {
    pub(crate) motion: Vec<Pointer>,
}

impl State {
    /// What was only said once must not get lost with a state that nobody read.
    pub(crate) fn after(mut self, earlier: Self) -> Self {
        self.copied = self.copied.or(earlier.copied);
        for (tab, icon) in earlier.icons {
            self.icons.entry(tab).or_insert(icon);
        }
        self
    }
}
