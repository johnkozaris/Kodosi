use std::{
    collections::HashMap,
    ops::RangeInclusive,
    sync::{Arc, LazyLock},
};

use package::Pieces;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use text::{Node, Schema};

use crate::Op;

static SCHEMA: LazyLock<Schema> =
    LazyLock::new(|| Schema::built_in(include_str!("../schema.json")));

pub(crate) fn schema() -> &'static Schema {
    &SCHEMA
}

pub(crate) const SLIDE_IDS: RangeInclusive<u64> = 256..=2_147_483_647;
pub(crate) const SHAPE_IDS: RangeInclusive<u64> = 0..=4_294_967_295;
pub(crate) const ROOT_SHAPE: u64 = 1;

pub(crate) fn number_in(id: &str, range: &RangeInclusive<u64>) -> Option<u64> {
    if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    id.parse().ok().filter(|number| range.contains(number))
}

pub struct Pptx;

/// Where a shape stands on its slide, in the file's own unit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    pub rotation: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shape {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub placeholder: Option<String>,
    #[serde(flatten)]
    pub frame: Frame,
    pub geometry: Option<String>,
    pub fill: Option<String>,
    pub line: Option<String>,
    pub asset: Option<String>,
    pub link: Option<Value>,
    #[serde(with = "tree")]
    pub text: Option<Node>,
    pub look: Value,
    pub order: u64,
    /// The piece of the file that it is, unless it was drawn here.
    pub source: Option<String>,
}

mod tree {
    use serde::{Deserialize as _, Deserializer, Serialize as _, Serializer, de::Error as _};
    use serde_json::Value;
    use text::Node;

    use super::schema;

    pub(super) fn serialize<S: Serializer>(tree: &Option<Node>, to: S) -> Result<S::Ok, S::Error> {
        tree.as_ref()
            .map(|tree| tree.to_json(schema()))
            .serialize(to)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<Node>, D::Error> {
        Option::<Value>::deserialize(from)?
            .map(|tree| Node::from_json(schema(), &tree))
            .transpose()
            .map_err(D::Error::custom)
    }
}

/// The frame and the fill that the piece of a shape states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sourced {
    pub(crate) frame: Frame,
    pub(crate) fill: Option<String>,
}

impl Sourced {
    pub(crate) fn of(shape: &Shape) -> Self {
        Self {
            frame: shape.frame,
            fill: shape.fill.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Slide {
    pub id: String,
    pub position: f64,
    pub shapes: Vec<Shape>,
    pub behind: Vec<Shape>,
    pub background: Option<String>,
    #[serde(skip)]
    pub part: Option<String>,
    #[serde(skip)]
    pub text_look: Value,
    #[serde(skip)]
    pub last_shape: u64,
    #[serde(skip)]
    pub sources: HashMap<String, Sourced>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Model {
    pub(crate) width: i64,
    pub(crate) height: i64,
    /// A copy of the deck shares the slides that it does not change.
    pub(crate) slides: Vec<Arc<Slide>>,
    pub(crate) theme: Value,
    #[serde(skip)]
    pub(crate) pieces: Pieces,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShapeFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<i64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "named"
    )]
    pub fill: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "named"
    )]
    pub line: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<u64>,
}

fn named<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Change {
    Shape {
        slide: String,
        shape: String,
        fields: ShapeFields,
    },
    Text {
        slide: String,
        shape: String,
        steps: Vec<Value>,
        #[serde(default, skip_serializing_if = "Pieces::is_empty")]
        keep: Pieces,
    },
    MoveSlide {
        slide: String,
        position: f64,
    },
    AddSlide {
        slide: String,
        position: f64,
    },
    RemoveSlide {
        slide: String,
    },
    AddShape {
        slide: String,
        shape: Shape,
        #[serde(default, skip_serializing_if = "Pieces::is_empty")]
        keep: Pieces,
    },
    RemoveShape {
        slide: String,
        shape: String,
    },
    Ops {
        ops: Vec<Op>,
    },
    Group {
        changes: Vec<Self>,
    },
}

/// A slide by its id, or all of them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Part {
    pub slide: Option<String>,
}

impl Model {
    pub(crate) fn slide(&self, id: &str) -> Option<&Arc<Slide>> {
        self.slides.iter().find(|slide| slide.id == id)
    }

    pub(crate) fn slide_mut(&mut self, id: &str) -> Option<&mut Slide> {
        let slide = self.slides.iter_mut().find(|slide| slide.id == id);
        slide.map(Arc::make_mut)
    }

    pub(crate) fn sort_slides(&mut self) {
        self.slides
            .sort_by(|left, right| left.position.total_cmp(&right.position));
    }
}
