//! Rows and columns that come and go, with everything that stands on them or names them.

use std::collections::BTreeMap;

use document::Refused;

use super::check::{no_sheet, not_there, sheet_with_cells, within};
use crate::{
    formula::{MOST_COLUMNS, MOST_ROWS, Shift, shift_formula},
    model::{Model, Sheet},
};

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

pub(super) fn move_lines(model: &mut Model, id: &str, shift: Shift) -> Result<(), Refused> {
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
    model
        .tables
        .retain_mut(|table| table.sheet != id || table.follow(shift));
    for defined in &mut model.names {
        defined.text = shift_formula(&defined.text, false, &name, shift);
    }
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
    Ok(())
}

fn moved_keys<Value: Clone>(lines: &BTreeMap<u32, Value>, shift: Shift) -> BTreeMap<u32, Value> {
    lines
        .iter()
        .filter_map(|(line, value)| Some((shift.line(*line)?, value.clone())))
        .collect()
}
