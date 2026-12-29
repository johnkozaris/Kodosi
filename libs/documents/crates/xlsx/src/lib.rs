mod apply;
mod blank;
mod calculate;
mod formats;
mod formula;
mod merge;
mod model;
mod ops;
mod place;
mod read;
mod table;
mod write;

use std::{borrow::Cow, collections::HashSet};

use document::{Assets, FileIds, Format, Ordered, Refused, Unreadable, Unwritable};

pub use blank::new_file;
pub use model::{Cell, CellChange, Change, Model, Part, Value, Xlsx};
pub use ops::Op;

/// Each op with its fields, as an agent reads them.
pub const GUIDE: &str = include_str!("../guide.txt");

impl Format for Xlsx {
    type Model = Model;
    type Change = Change;
    type Part = Part;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        read::read(file)
    }

    fn file_ids(model: &Model) -> FileIds {
        FileIds {
            last_number: model.last_number,
            aliases: model
                .sheets
                .iter()
                .filter(|tab| tab.id != tab.number.to_string())
                .map(|tab| (tab.number, tab.id.clone()))
                .collect(),
        }
    }

    fn match_ids(file: &mut Model, ids: &FileIds) {
        let reserved: HashSet<_> = ids.aliases.values().collect();
        file.last_number = ids.last_number;
        let old: Vec<_> = file.sheets.iter().map(|tab| tab.id.clone()).collect();
        for tab in &mut file.sheets {
            file.last_number = file.last_number.max(tab.number);
            if let Some(alias) = ids.aliases.get(&tab.number) {
                tab.id.clone_from(alias);
            } else {
                // Start fresh for each candidate. A numeric editor ID can
                // already belong to a different sheet in a sparse workbook.
                tab.id = tab.number.to_string();
                while reserved.contains(&tab.id) {
                    tab.id.push('_');
                }
            }
        }
        for table in &mut file.tables {
            if let Some(index) = old.iter().position(|id| *id == table.sheet) {
                table.sheet.clone_from(&file.sheets[index].id);
            }
        }
    }

    fn snapshot(model: &Model) -> serde_json::Value {
        model.snapshot()
    }

    fn with_results<'m>(
        model: &'m Model,
        file: impl FnOnce() -> Option<Cow<'m, Model>>,
        since: &[Ordered<Change>],
    ) -> Cow<'m, Model> {
        write::with_results(model, file, since, calculate::CALCULATION_TIME)
    }

    fn sendable(model: &Model, change: &Change) -> Result<(), String> {
        apply::submission(model, change)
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

    /// Cell by cell. Otherwise an older copy of the file passes for the newest one with many cells changed.
    fn distance(changes: &[Change]) -> usize {
        let cells = changes.iter().map(|change| match change {
            Change::Cells { cells, .. } => cells.len(),
            _ => 1,
        });
        cells.sum()
    }

    fn can_merge(
        base: &Model,
        live: &Model,
        outside: &Model,
        changes: &[Change],
        since: &[Ordered<Change>],
    ) -> bool {
        merge::can_merge(base, live, outside, changes, since)
    }

    fn write(
        model: &Model,
        file: &[u8],
        since: &[Ordered<Change>],
        _assets: &Assets,
    ) -> Result<Vec<u8>, Unwritable> {
        write::write(model, file, since, calculate::CALCULATION_TIME)
    }

    fn follow_up(model: &Model, file: &[u8], since: &[Ordered<Change>]) -> Option<Change> {
        write::follow_up(model, file, since)
    }

    fn place_of(model: &Model, part: &Part) -> Option<serde_json::Value> {
        let sheet = match &part.sheet {
            Some(name) => model.named(name)?,
            None => {
                let [only] = model.sheets.as_slice() else {
                    return None;
                };
                only
            }
        };
        let [row, column, end_row, end_column] = formula::grid_range(part.range.as_ref()?)?;
        Some(serde_json::json!({
            "sheet": sheet.id, "row": row, "column": column, "endRow": end_row, "endColumn": end_column,
        }))
    }

    fn read_out(model: &Model, part: &Part) -> serde_json::Value {
        ops::read_out(model, part, calculate::CALCULATION_TIME)
    }

    fn check(model: &Model) -> serde_json::Value {
        ops::check(model, calculate::CALCULATION_TIME)
    }

    fn map_places<'a>(places: impl Iterator<Item = &'a mut serde_json::Value>, change: &Change) {
        for place in places {
            place::map(place, change);
        }
    }

    fn retarget(place: &serde_json::Value, change: &Change) -> Option<serde_json::Value> {
        let sheet = place.get("sheet")?.as_str()?;
        match change {
            Change::RemoveSheet { sheet: id } if id == sheet => Some(serde_json::Value::Null),
            Change::Group { changes } => Self::retarget_group(place, changes),
            _ => None,
        }
    }

    fn describe_place(model: &Model, place: &serde_json::Value) -> serde_json::Value {
        place::describe(model, place)
    }
}

#[cfg(test)]
mod tests;
