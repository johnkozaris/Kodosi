mod apply;
mod blank;
mod merge;
mod model;
mod ops;
mod place;
mod read;
mod styles;
mod tracked;
mod writable;
mod write;

use document::{Assets, Format, Ordered, Refused, Unreadable, Unwritable};
use serde_json::{Value, json};

pub use blank::new_file;
pub use merge::Written;
pub use model::{Change, Docx, Model, Part};
pub use ops::Op;

/// Each op with its fields, as an agent reads them.
pub const GUIDE: &str = include_str!("../guide.txt");

impl Format for Docx {
    type Model = Model;
    type Change = Change;
    type Part = Part;

    fn read(file: &[u8], assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file, assets)
    }

    fn snapshot(model: &Model) -> Value {
        json!({
            "doc": model.doc.to_json(model::schema()),
            "view": model.view,
        })
    }

    fn sendable(_model: &Model, change: &Change) -> Result<(), String> {
        match change {
            Change::Steps { keep, sources, .. } if keep.is_empty() && sources.is_empty() => Ok(()),
            Change::Ops { .. } => Ok(()),
            Change::Steps { .. } | Change::Written(_) => {
                Err("Only the server merges a write of another program.".to_owned())
            }
        }
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        assets: &mut Assets,
    ) -> Result<Change, Refused> {
        apply::apply(model, change, since, assets)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        merge::compare(from, to)
    }

    fn distance(changes: &[Change]) -> usize {
        match changes {
            [Change::Written(written)] => written.distance(),
            _ => changes.len(),
        }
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
        let id = part.block.as_ref()?;
        let mut start = 0;
        for node in model.doc.content().children() {
            if apply::block_id(node) == Some(id) {
                let from = start + usize::from(!node.is_leaf());
                return Some(json!({"from": from, "to": from + node.content().size()}));
            }
            start += node.node_size();
        }
        None
    }

    fn read_out(model: &Model, part: &Part) -> Value {
        ops::read_out(model, part)
    }

    fn check(model: &Model) -> Value {
        json!({ "trackedChanges": tracked::count(&model.doc) })
    }

    fn map_places<'a>(places: impl Iterator<Item = &'a mut Value>, change: &Change) {
        if let Change::Steps { steps, .. } = change {
            text::Selection::map(places, model::schema(), steps);
        }
    }

    fn describe_place(model: &Model, place: &Value) -> Value {
        place::describe(&model.doc, place)
    }
}

#[cfg(test)]
mod tests;
