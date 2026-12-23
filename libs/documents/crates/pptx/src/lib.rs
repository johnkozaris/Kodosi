mod apply;
mod blank;
mod merge;
mod model;
mod ops;
mod read;
mod writable;
mod write;

use document::{Answer, Assets, Format, Ordered, Refused, Snapshot, Unreadable, Unwritable};
use serde_json::{Value, json};

pub use blank::new_file;
pub use model::{Change, Model, Pptx, Query, Shape, ShapeFields, Slide};
pub use ops::Op;

/// Each op with its fields, as an agent reads them.
pub const GUIDE: &str = include_str!("../guide.txt");

impl Format for Pptx {
    type Model = Model;
    type Change = Change;
    type Query = Query;

    fn read(file: &[u8], assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file, assets)
    }

    fn snapshot(model: &Model) -> Snapshot {
        Snapshot(json!(model))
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

    fn query_place(model: &Model, query: &Query) -> Option<Value> {
        let Query::Read { slide: Some(id) } = query else {
            return None;
        };
        Some(json!({"slide": model.slide(id)?.id}))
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

    fn query(model: &Model, query: Query) -> Answer {
        Answer(ops::answer(model, &query))
    }
}

#[cfg(test)]
mod tests;
