mod apply;
mod blank;
mod merge;
mod model;
mod ops;
mod read;
mod writable;
mod write;

use document::{Assets, Format, Ordered, Refused, Unreadable, Unwritable};
use serde_json::{Value, json};

pub use blank::new_file;
pub use model::{Change, Model, Part, Pptx, Shape, ShapeFields, Slide};
pub use ops::Op;

/// Each op with its fields, as an agent reads them.
pub const GUIDE: &str = include_str!("../guide.txt");

impl Format for Pptx {
    type Model = Model;
    type Change = Change;
    type Part = Part;

    fn read(file: &[u8], assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file, assets)
    }

    fn snapshot(model: &Model) -> Value {
        json!(model)
    }

    fn sendable(_model: &Model, change: &Change) -> Result<(), String> {
        match change {
            Change::Text { keep, .. } | Change::AddShape { keep, .. } if !keep.is_empty() => {
                Err("Only the server merges a write of another program.".to_owned())
            }
            Change::Shape { fields, .. } => writable::sendable_fields(fields),
            Change::AddShape { shape, .. } => shape
                .fill
                .as_deref()
                .map_or(Ok(()), writable::writable_fill),
            Change::Group { changes } => changes.iter().try_for_each(|c| Self::sendable(_model, c)),
            _ => Ok(()),
        }
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        _assets: &mut Assets,
    ) -> Result<Change, Refused> {
        apply::apply(model, change, since)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        merge::compare(from, to)
    }

    /// A text counts by its paragraphs. Otherwise an older copy of the file passes for the newest one.
    fn distance(changes: &[Change]) -> usize {
        let parts = changes.iter().map(|change| match change {
            Change::Text { steps, .. } => steps.len(),
            _ => 1,
        });
        parts.sum()
    }

    fn can_merge(
        _base: &Model,
        _live: &Model,
        _outside: &Model,
        changes: &[Change],
        since: &[Ordered<Change>],
    ) -> bool {
        merge::can_merge(changes, since)
    }

    fn write(
        model: &Model,
        file: &[u8],
        _since: &[Ordered<Change>],
        assets: &Assets,
    ) -> Result<Vec<u8>, Unwritable> {
        write::write(model, file, assets)
    }

    fn place_of(model: &Model, part: &Part) -> Option<Value> {
        let slide = model.slide(part.slide.as_ref()?)?;
        Some(json!({ "slide": slide.id }))
    }

    fn retarget(place: &Value, change: &Change) -> Option<Value> {
        let slide = place.get("slide")?.as_str()?;
        match change {
            Change::RemoveSlide { slide: id } if id == slide => Some(Value::Null),
            Change::RemoveShape { slide: id, shape }
                if id == slide && place.get("shape")?.as_str()? == shape =>
            {
                Some(json!({ "slide": slide }))
            }
            Change::Group { changes } => Self::retarget_group(place, changes),
            _ => None,
        }
    }

    fn read_out(model: &Model, part: &Part) -> Value {
        ops::read_out(model, part)
    }

    fn check(model: &Model) -> Value {
        ops::check(model)
    }
}

#[cfg(test)]
mod tests;
