use serde::{Deserialize, Serialize};
use stream::{
    Region, Size, Viewing,
    viewer::{Input, Receipt},
};

use crate::link::{Access, Away, CursorCache, Pointer, Shape, Source, Sources};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ToScreen {
    Watch {
        size: Size,
        #[serde(flatten)]
        viewing: Viewing,
        #[serde(default)]
        opened: bool,
        #[serde(default)]
        command_key: bool,
    },
    Size {
        size: Size,
    },
    Input {
        input: Input,
    },
    WindowInput {
        generation: u64,
        input: Input,
    },
    Show {
        source: Source,
    },
    Look {
        source: Source,
        region: Option<Region>,
        #[serde(default)]
        claim: bool,
    },
    Paste {
        text: String,
    },
    #[serde(untagged)]
    Receipt(Receipt),
}

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Motion {
    #[serde(rename = "move")]
    pub(crate) pointer: Option<Pointer>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) sources: Option<Sources>,
    pub(crate) source: Option<Source>,
    pub(crate) width: f64,
    pub(crate) height: f64,
    pub(crate) pointer: Option<Pointer>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) shapes: Vec<Shape>,
    pub(crate) access: Access,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) away: Option<Away>,
    pub(crate) control: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) generation: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) copied: Option<String>,
}

impl State {
    /// The viewer does not get the pictures of pointers in this state after all.
    pub(crate) fn take_back_shapes(&mut self, given: &mut CursorCache<()>) {
        for shape in self.shapes.drain(..) {
            given.forget(shape.id);
        }
    }

    pub(crate) fn after(mut self, earlier: Self) -> Self {
        if self.sources.is_none() {
            self.sources = earlier.sources;
        }
        if self.copied.is_none()
            && self.control
            && self.access.screen
            && self.away.is_none()
            && self.source == earlier.source
        {
            self.copied = earlier.copied;
        }
        self
    }
}
