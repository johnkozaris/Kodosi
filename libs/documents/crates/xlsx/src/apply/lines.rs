//! Rows and columns that come and go, with everything that stands on them or names them.

use std::collections::BTreeMap;

use document::Refused;

use super::check::{no_sheet, not_there, sheet_with_cells, within};
use crate::{
    formula::{MOST_COLUMNS, MOST_ROWS, Shift, shift_formula},
    model::{DefinedName, Model, Move, Sheet},
    table::Table,
};

/// How many moves of lines can be taken back.
const MOST_MOVES: usize = 32;

impl Move {
    /// What is left of the names and tables after it, in a sheet of this name.
    fn after(&self, name: &str) -> (Vec<DefinedName>, Vec<Table>) {
        let (mut names, mut tables) = (self.names.clone(), self.tables.clone());
        for defined in &mut names {
            defined.text = shift_formula(&defined.text, false, name, self.shift);
        }
        tables.retain_mut(|table| table.sheet != self.sheet || table.follow(self.shift));
        (names, tables)
    }
}

/// Whether something that a sheet holds would fall off its end.
fn would_overflow(sheet: &Sheet, shift: Shift) -> bool {
    let falls = |row: u32, column: u32| {
        let line = if shift.rows { row } else { column };
        shift.count > 0 && shift.line(line).is_none()
    };
    sheet.cells.keys().any(|&(row, column)| falls(row, column))
        || sheet
            .merges
            .iter()
            .any(|&[_, _, bottom, right]| falls(bottom, right))
}

/// Says whether names or tables are again what they were before the last move, because this one takes it back.
/// Lines that go cut what ends there, and lines that come do not make it longer.
pub(super) fn move_lines(model: &mut Model, id: &str, shift: Shift) -> Result<bool, Refused> {
    let limit = if shift.rows { MOST_ROWS } else { MOST_COLUMNS };
    if shift.count == 0 || shift.at.saturating_add(shift.count.unsigned_abs()) > limit {
        return Err(not_there());
    }
    let target = sheet_with_cells(&mut model.sheets, id)?;
    if would_overflow(target, shift) {
        return Err(not_there());
    }
    let frozen = target.frozen.moved(shift);
    within([frozen.top.saturating_add(frozen.rows)], true)?;
    within([frozen.left.saturating_add(frozen.columns)], false)?;
    let name = target.name.clone();
    let now = Move {
        sheet: id.to_owned(),
        shift,
        names: std::mem::take(&mut model.names),
        tables: std::mem::take(&mut model.tables),
    };
    let after = now.after(&name);
    let last = model.moves.pop_if(|last| {
        let (names, tables) = last.after(&name);
        let is_back = last.sheet == id && last.shift == shift.back();
        is_back && names == now.names && tables == now.tables
    });
    let before = last.map(|last| (last.names, last.tables));
    let is_restored = before.as_ref().is_some_and(|before| *before != after);
    if before.is_none() {
        if model.moves.len() == MOST_MOVES {
            model.moves.remove(0);
        }
        model.moves.push(now);
    }
    (model.names, model.tables) = before.unwrap_or(after);
    for sheet in &mut model.sheets {
        let own = sheet.id == id;
        for cell in sheet.cells.values_mut() {
            if let Some(formula) = &mut cell.formula {
                *formula = shift_formula(formula, own, &name, shift);
            }
        }
    }
    let sheet = model.sheet_mut(id).ok_or_else(|| no_sheet(id))?;
    let cells = std::mem::take(&mut sheet.cells);
    sheet.cells = cells
        .into_iter()
        .filter_map(|((row, column), cell)| {
            let key = if shift.rows {
                (shift.line(row)?, column)
            } else {
                (row, shift.line(column)?)
            };
            Some((key, cell))
        })
        .collect();
    sheet.merges = std::mem::take(&mut sheet.merges)
        .into_iter()
        .filter_map(|merge| shift.range(merge))
        .filter(|[top, left, bottom, right]| (top, left) != (bottom, right))
        .collect();
    let (sizes, looks, hidden) = if shift.rows {
        (
            &mut sheet.heights,
            &mut sheet.row_looks,
            &mut sheet.hidden_rows,
        )
    } else {
        sheet.column_styles = moved_keys(&sheet.column_styles, shift);
        (
            &mut sheet.widths,
            &mut sheet.column_looks,
            &mut sheet.hidden_columns,
        )
    };
    *sizes = moved_keys(sizes, shift);
    *looks = moved_keys(looks, shift);
    *hidden = hidden.iter().filter_map(|line| shift.line(*line)).collect();
    sheet.frozen = frozen;
    for (ranges, _) in &mut sheet.links {
        *ranges = shift.ranges(ranges);
    }
    sheet.links.retain(|(ranges, _)| !ranges.is_empty());
    Ok(is_restored)
}

fn moved_keys<Value: Clone>(lines: &BTreeMap<u32, Value>, shift: Shift) -> BTreeMap<u32, Value> {
    lines
        .iter()
        .filter_map(|(line, value)| Some((shift.line(*line)?, value.clone())))
        .collect()
}
