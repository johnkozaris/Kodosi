use bytes::Bytes;
use serde::{Deserialize, Serialize};
use stream::{Codec, Encoded, EncoderCommand, Settings, Size};

use crate::message::{Dialog, MenuItem};

pub const AS_ROOT: i32 = 73;

pub const MOST_ICON: usize = 12 * 1024;

pub const VERSION: u32 = 11;

/// One answer of DevTools can hold a whole picture, a document or the tree of a page.
pub const MOST_DEVTOOLS: usize = 256 * 1024 * 1024;

/// A binary message starts with its window. The flags of a picture follow, or `SOUND`, which no picture has.
const WINDOW: usize = 8;
const STILL: u8 = 32;
const SOUND: u8 = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub port: u16,
    pub token: String,
}

impl Address {
    pub fn path(&self) -> String {
        format!("/{}/{VERSION}", self.token)
    }

    pub fn devtools_path(&self) -> String {
        format!("{}/devtools", self.path())
    }
}

/// The pages of a window in the order of its tabs, and the one that is in front.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pages {
    pub addresses: Vec<String>,
    pub front: usize,
}

impl Pages {
    pub fn in_front(&self) -> Option<&str> {
        self.addresses.get(self.front).map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToEngine {
    OpenWindow {
        window: i64,
        pages: Pages,
        size: Size,
    },
    Resize {
        window: i64,
        size: Size,
    },
    Listen {
        window: i64,
        selection: u32,
        stream: Option<u32>,
    },
    Capture {
        window: i64,
        tab: i64,
        settings: Settings,
    },
    Stop {
        window: i64,
    },
    Encoder {
        window: i64,
        command: EncoderCommand,
    },
    Layer {
        window: i64,
        tab: Option<i64>,
    },
    Still {
        window: i64,
    },
    Activate {
        tab: i64,
    },
    NewTab {
        window: i64,
        address: String,
        ask: i64,
    },
    CloseTab {
        tab: i64,
    },
    Dialog {
        tab: i64,
        // Viewers answer the displayed prompt. CDP addresses a tab's current prompt.
        id: Option<String>,
        accept: bool,
        text: Option<String>,
    },
    CloseWindow {
        window: i64,
    },
    Pick {
        tab: i64,
        frame: i64,
        menu: u32,
        choice: Option<u32>,
    },
    OpenPage {
        page: i64,
        width: u32,
        height: u32,
    },
    ResizePage {
        page: i64,
        width: u32,
        height: u32,
    },
    ClosePage {
        page: i64,
    },
    Adblock {
        enabled: bool,
        excluded: Vec<String>,
    },
    Back {
        tab: i64,
    },
    Forward {
        tab: i64,
    },
    Reload {
        tab: i64,
    },
    Quit,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineTab {
    pub id: i64,
    pub window: i64,
    pub target: Option<String>,
    pub title: String,
    pub address: String,
    pub selection: Option<u32>,
    pub loading: bool,
    pub blocked: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dialog: Option<Dialog>,
    /// The number that came with the wish to open it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FromEngine {
    Encodes {
        codecs: Vec<Codec>,
    },
    Tabs {
        tabs: Vec<EngineTab>,
    },
    Shape {
        tab: i64,
        shape: String,
    },
    Menu {
        tab: i64,
        frame: i64,
        menu: u32,
        items: Vec<MenuItem>,
    },
    Context {
        tab: i64,
        selection: String,
        link: Option<String>,
    },
    Copied {
        tab: i64,
        text: String,
    },
    Icon {
        tab: i64,
        png: String,
    },
    Failed {
        window: i64,
        problem: String,
    },
    Layer {
        window: i64,
        context: u32,
        revision: u32,
    },
    NoLayer {
        window: i64,
        problem: String,
    },
    PageOpened {
        page: i64,
        target: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncodedFrame {
    pub window: i64,
    pub still: bool,
    pub picture: Encoded,
}

impl EncodedFrame {
    pub fn to_message(&self) -> Vec<u8> {
        let mut message = Vec::with_capacity(WINDOW + self.picture.most_len());
        message.extend_from_slice(&self.window.to_be_bytes());
        let flags = if self.still { STILL } else { 0 };
        self.picture.write(flags, &mut message);
        message
    }

    pub fn from_message(message: &Bytes) -> Option<Self> {
        let window = i64::from_be_bytes(*message.first_chunk()?);
        let (flags, picture) = Encoded::read(message.slice(WINDOW..))?;
        let still = flags == STILL;
        let valid = if still {
            picture.detail.is_none()
        } else {
            flags == 0
        };
        valid.then_some(Self {
            window,
            still,
            picture,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EncodedSound {
    pub window: i64,
    pub packet: stream::sound::Packet,
}

impl EncodedSound {
    pub fn to_message(&self) -> Vec<u8> {
        let mut message = Vec::with_capacity(WINDOW + 1 + self.packet.encoded_len());
        message.extend_from_slice(&self.window.to_be_bytes());
        message.push(SOUND);
        self.packet.write_to(&mut message);
        message
    }

    pub fn from_message(message: &Bytes) -> Option<Self> {
        if message.get(WINDOW) != Some(&SOUND) {
            return None;
        }
        Some(Self {
            window: i64::from_be_bytes(*message.first_chunk()?),
            packet: stream::sound::Packet::decode(&message.slice(WINDOW + 1..))?,
        })
    }
}
