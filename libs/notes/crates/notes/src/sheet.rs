//! What is said about a sheet: the strokes that several devices draw together on something that a canvas shows.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::ink::{Stroke, StrokeId};

/// The pictures and the strokes of one sheet together. A message to an agent carries as much.
pub const MOST_SHEET_BYTES: usize = 32 * 1024 * 1024;

/// What the strokes are on, held still. It counts in its own pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Place {
    pub shows: Shows,
    pub width: f64,
    /// The height of one view of it.
    pub height: f64,
    /// The height of all of it. A picture alone is one view.
    pub whole: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum Shows {
    /// This version of the file.
    Revision(u64),
    /// The page at this address in the browser.
    Address(String),
}

/// A picture of one view. The device that began a sheet makes all of them, so they have an order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Still {
    pub sheet: String,
    pub index: usize,
    pub mime: String,
    /// In base64.
    pub data: String,
    /// The line that it begins with.
    pub top: f64,
    /// What hung over the page in it: left, top, width and height of each.
    pub over: Vec<[f64; 4]>,
}

/// A stroke, and who drew it. A person's own strokes have no name, whichever of their devices they are from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Mark {
    #[serde(flatten)]
    pub stroke: Stroke,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct Sheet {
    pub id: String,
    pub place: Place,
    /// How many pictures it has.
    pub stills: usize,
    /// The later ones lie over the earlier ones.
    pub marks: Vec<Mark>,
}

/// What a device says. Nothing comes of it when it names another sheet than the one that is there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ToSheet {
    /// Comes first over each connection: the sheet that the device has, and how many of its pictures.
    Look {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        sheet: Option<String>,
        stills: usize,
    },
    /// The first strokes, and the picture that they are on, which names the new sheet. Nothing comes of it when
    /// somebody else was first.
    Begin {
        place: Place,
        still: Still,
        add: Vec<Stroke>,
    },
    /// The next picture.
    Still(Still),
    /// Somebody looks at this line here, and no picture shows it.
    Want { sheet: String, line: f64 },
    Change {
        sheet: String,
        add: Vec<Stroke>,
        drop: Vec<StrokeId>,
    },
}

/// What a device hears.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum FromSheet {
    /// All that is there. The pictures that the device does not have come after it. Without a sheet nobody
    /// draws there, or nobody any more.
    Sheet {
        sheet: Option<Sheet>,
    },
    Still(Still),
    /// Another device wants a picture that begins at this line. The one that began the sheet makes it.
    Want {
        sheet: String,
        line: f64,
    },
    /// What came of the strokes that somebody named: each one is on the sheet now, or it is not. Also the
    /// device that named them hears it.
    Changed {
        sheet: String,
        add: Vec<Mark>,
        drop: Vec<StrokeId>,
    },
}
