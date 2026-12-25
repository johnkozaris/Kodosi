mod check;
mod lines;

use std::collections::{BTreeMap, HashMap};

pub(crate) use check::submission;
use check::{check_ranges, no_sheet, not_there, sheet_with_cells, whole_columns, within};
use document::{Ordered, Refused};
use lines::move_lines;

use crate::{
    formula::{MOST_COLUMNS, MOST_ROWS, SheetEdits, edit_sheets},
    model::{CellChange, Change, Frozen, Look, Model, Sheet},
    ops,
};

fn is_behind(change: &Change, since: &[Ordered<Change>]) -> bool {
    match change {
        Change::Group { changes } => changes.iter().any(|change| is_behind(change, since)),
        _ if change.is_tab_edit() => false,
        _ => change
            .sheet()
            .is_some_and(|sheet| since.iter().any(|entry| entry.change.moves_lines(sheet))),
    }
}

fn refers_to_style(change: &Change) -> bool {
    match change {
        Change::Cells { cells, .. } => cells
            .iter()
            .any(|cell| cell.style.flatten().is_some() && cell.look.is_none()),
        Change::Group { changes } => changes.iter().any(refers_to_style),
        _ => false,
    }
}

fn sheet_edits(model: &Model, change: &Change, names: &mut SheetEdits) {
    match change {
        Change::RenameSheet { sheet, name } => {
            if let Some(old) = model.sheet(sheet) {
                names.insert(old.name.to_uppercase(), Some(name.clone()));
            }
        }
        Change::RemoveSheet { sheet } => {
            if let Some(old) = model.sheet(sheet) {
                names.insert(old.name.to_uppercase(), None);
            }
        }
        Change::Group { changes } => {
            for change in changes {
                sheet_edits(model, change, names);
            }
        }
        _ => {}
    }
}

fn update_references(model: &mut Model, names: &SheetEdits) {
    if names.is_empty() {
        return;
    }
    for defined in &mut model.names {
        edit_sheets(&mut defined.text, names);
    }
    for sheet in &mut model.sheets {
        for cell in sheet.cells.values_mut() {
            if let Some(formula) = &mut cell.formula {
                edit_sheets(formula, names);
            }
        }
    }
}

pub(crate) fn apply(
    model: &mut Model,
    change: Change,
    since: &[Ordered<Change>],
) -> Result<Change, Refused> {
    let agent = matches!(change, Change::Ops { .. });
    let mut change = if let Change::Ops { ops } = change {
        let expanded = Change::Group {
            changes: ops::to_changes(model, &ops, since)?,
        };
        submission(model, &expanded).map_err(Refused::Invalid)?;
        expanded
    } else {
        change
    };
    ops::check_conflicts(&change, model, since, agent)?;
    if is_behind(&change, since) {
        return Err(Refused::Behind(
            "Rows or columns moved. Read the sheet again and retry with the current cell addresses.".to_owned(),
        ));
    }

    if since
        .iter()
        .any(|entry| matches!(entry.change, Change::Styles { .. }))
        && refers_to_style(&change)
    {
        return Err(Refused::Behind(
            "The workbook styles changed. Read the sheet again.".to_owned(),
        ));
    }
    let mut remaining = MOST_ROWS;
    check_ranges(&change, &mut remaining, model.looks.len())?;

    let mut names = SheetEdits::new();
    sheet_edits(model, &change, &mut names);
    if let Change::Group { changes } = &change
        && !validate_cell_batch(model, changes)?
    {
        let mut copy = model.clone();
        apply_one(&mut copy, &mut change)?;
        *model = copy;
    } else {
        apply_one(model, &mut change)?;
    }
    update_references(model, &names);
    Ok(change)
}

fn validate_cell_batch(model: &mut Model, changes: &[Change]) -> Result<bool, Refused> {
    for change in changes {
        match change {
            Change::Cells { sheet, cells } => {
                cell_target(&mut model.sheets, sheet, cells)?;
            }
            Change::Clear { sheet, .. } | Change::Format { sheet, .. } => {
                sheet_with_cells(&mut model.sheets, sheet)?;
            }
            _ => return Ok(false),
        }
    }
    Ok(true)
}

fn cell_target<'m>(
    sheets: &'m mut [Sheet],
    id: &str,
    cells: &[CellChange],
) -> Result<&'m mut Sheet, Refused> {
    if cells
        .iter()
        .any(|cell| cell.row >= MOST_ROWS || cell.column >= MOST_COLUMNS)
    {
        return Err(not_there());
    }
    sheet_with_cells(sheets, id)
}

fn apply_one(model: &mut Model, change: &mut Change) -> Result<(), Refused> {
    match change {
        Change::Cells { sheet, cells } => {
            let target = cell_target(&mut model.sheets, sheet, cells)?;
            for cell in cells {
                if let Some(look) = &cell.look {
                    cell.style = Some(Some(look_index(&mut model.looks, look)));
                }
                set_cell(target, cell);
            }
        }
        Change::Clear { sheet, range } => {
            let cells = &mut sheet_with_cells(&mut model.sheets, sheet)?.cells;
            let [top, left, bottom, right] = *range;
            cells
                .extract_if((top, left)..=(bottom, right), |&(_, column), cell| {
                    if !(left..=right).contains(&column) {
                        return false;
                    }
                    cell.value = None;
                    cell.iso_date = false;
                    cell.formula = None;
                    cell.kept = None;
                    cell.style.is_none()
                })
                .for_each(drop);
        }
        Change::Format {
            sheet,
            range,
            look,
            style: assigned,
        } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            let style = look_index(&mut model.looks, look);
            *assigned = Some(style);
            let [top, left, bottom, right] = *range;
            if whole_columns(*range) {
                target
                    .column_styles
                    .extend((left..=right).map(|col| (col, style)));
                for (&(_, column), cell) in &mut target.cells {
                    if (left..=right).contains(&column) {
                        cell.style = Some(style);
                    }
                }
            } else {
                for row in top..=bottom {
                    for column in left..=right {
                        target.cells.entry((row, column)).or_default().style = Some(style);
                    }
                }
            }
        }
        Change::ColumnStyle {
            sheet,
            column,
            look,
            style: assigned,
        } => {
            within([*column], false)?;
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            if let Some(look) = look {
                let style = look_index(&mut model.looks, look);
                *assigned = Some(style);
                target.column_styles.insert(*column, style);
            } else {
                *assigned = None;
                target.column_styles.remove(column);
            }
        }
        Change::Rows { .. } | Change::Columns { .. } => {
            if let Some((sheet, shift)) = change.shift()
                && move_lines(model, sheet, shift)?
            {
                // So the pages hear of it, and a restart needs no memory of the moves.
                let restored = Change::Workbook {
                    order: None,
                    names: Some(model.names.clone()),
                    tables: Some(model.tables.clone()),
                };
                let changes = vec![change.clone(), restored];
                *change = Change::Group { changes };
            }
        }
        Change::AddSheet {
            id,
            name,
            index,
            source,
        } => {
            if model.sheet(id).is_some() {
                return Err(Refused::Invalid(format!(
                    "The sheet {name} is there already."
                )));
            }
            let mut sheet = Sheet {
                id: id.clone(),
                name: name.clone(),
                ..Sheet::default()
            };
            if let Some(source) = source {
                if model
                    .sheets
                    .iter()
                    .any(|known| known.number == source.number)
                {
                    return Err(Refused::Invalid(format!(
                        "The sheet number {} is already in use.",
                        source.number
                    )));
                }
                sheet.number = source.number;
                sheet.chart = source.chart;
            } else {
                sheet.number = model
                    .last_number
                    .checked_add(1)
                    .ok_or_else(|| Refused::Invalid("No sheet number is available.".into()))?;
            }
            model.last_number = model.last_number.max(sheet.number);
            let end = model.sheets.len();
            model.sheets.insert(index.unwrap_or(end).min(end), sheet);
        }
        Change::RenameSheet { sheet, name } => {
            model
                .sheet_mut(sheet)
                .ok_or_else(|| no_sheet(sheet))?
                .name
                .clone_from(name);
        }
        Change::RemoveSheet { sheet } => {
            if model.sheets.len() == 1 {
                return Err(Refused::Invalid(
                    "A workbook keeps its last sheet.".to_owned(),
                ));
            }
            if let Some(index) = model.sheets.iter().position(|known| known.id == *sheet) {
                let removed = model.sheets.remove(index);
                model
                    .names
                    .retain(|name| name.sheet_number != Some(removed.number));
                model.tables.retain(|table| table.sheet != removed.id);
            }
        }
        Change::Size {
            sheet,
            widths,
            heights,
        } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            for (sizes, changes) in [(&mut target.widths, widths), (&mut target.heights, heights)] {
                for (&at, &size) in changes.iter() {
                    match size {
                        Some(size) => sizes.insert(at, size),
                        None => sizes.remove(&at),
                    };
                }
            }
        }
        Change::Merges { sheet, add, remove } => {
            let target = sheet_with_cells(&mut model.sheets, sheet)?;
            target.merges.retain(|merge| !remove.contains(merge));
            for merge in add.iter() {
                if !target.merges.contains(merge) {
                    target.merges.push(*merge);
                }
            }
        }
        Change::Hidden {
            sheet,
            rows,
            columns,
        } => hide(sheet_with_cells(&mut model.sheets, sheet)?, rows, columns)?,
        Change::Freeze {
            sheet,
            top,
            left,
            rows,
            columns,
        } => {
            let frozen = Frozen::new(*top, *left, *rows, *columns);
            within([frozen.top.saturating_add(frozen.rows)], true)?;
            within([frozen.left.saturating_add(frozen.columns)], false)?;
            sheet_with_cells(&mut model.sheets, sheet)?.frozen = frozen;
        }
        Change::Workbook {
            order,
            names,
            tables,
        } => {
            if let Some(order) = order {
                let ranks: HashMap<_, _> =
                    order.iter().enumerate().map(|(i, &id)| (id, i)).collect();
                if ranks.len() != model.sheets.len()
                    || model.sheets.iter().any(|s| !ranks.contains_key(&s.number))
                {
                    return Err(Refused::Behind(
                        "The sheet list changed. Read the workbook again.".into(),
                    ));
                }
                model.sheets.sort_unstable_by_key(|s| ranks[&s.number]);
            }
            if let Some(names) = names {
                model.names.clone_from(names);
            }
            if let Some(tables) = tables {
                model.tables.clone_from(tables);
            }
        }
        Change::DateSystem { date1904 } => model.dates_from_1904 = *date1904,
        Change::Styles { first, end, looks } => replace_styles(model, *first, *end, looks)?,
        Change::Group { changes } => {
            for change in changes {
                apply_one(model, change)?;
            }
        }
        Change::Ops { .. } => {
            return Err(Refused::Invalid("Ops cannot hold ops.".to_owned()));
        }
    }
    Ok(())
}

fn hide(
    sheet: &mut Sheet,
    rows: &BTreeMap<u32, bool>,
    columns: &BTreeMap<u32, bool>,
) -> Result<(), Refused> {
    within(rows.keys().copied(), true)?;
    within(columns.keys().copied(), false)?;
    for (lines, hidden) in [
        (&mut sheet.hidden_rows, rows),
        (&mut sheet.hidden_columns, columns),
    ] {
        for (line, hide) in hidden {
            if *hide {
                lines.insert(*line);
            } else {
                lines.remove(line);
            }
        }
    }
    Ok(())
}

fn replace_styles(
    model: &mut Model,
    first: usize,
    end: usize,
    looks: &[Look],
) -> Result<(), Refused> {
    if first > end || end > model.looks.len() {
        return Err(Refused::Invalid("The workbook style table changed.".into()));
    }
    let previous = model.looks.len();
    let next = first.checked_add(looks.len()).ok_or_else(not_there)?;
    if next.saturating_add(previous - end) > u32::MAX as usize {
        return Err(not_there());
    }
    if next != end && previous > end {
        for sheet in &mut model.sheets {
            let cells = sheet
                .cells
                .values_mut()
                .filter_map(|cell| cell.style.as_mut());
            for index in cells.chain(sheet.column_styles.values_mut()) {
                let slot = *index as usize;
                if (end..previous).contains(&slot) {
                    *index = u32::try_from(next + (slot - end)).map_err(|_| not_there())?;
                }
            }
        }
    }
    model.looks.splice(first..end, looks.iter().cloned());
    Ok(())
}

fn look_index(looks: &mut Vec<Look>, look: &Look) -> u32 {
    let found = looks.iter().position(|known| known == look);
    let index = found.unwrap_or_else(|| {
        looks.push(look.clone());
        looks.len() - 1
    });
    u32::try_from(index).unwrap_or(0)
}

fn set_cell(sheet: &mut Sheet, change: &CellChange) {
    let key = (change.row, change.column);
    let cell = sheet.cells.entry(key).or_default();
    let new = cell.is_empty();
    if let Some(value) = &change.value {
        cell.value.clone_from(value);
        cell.iso_date = change.iso_date;
    }
    if let Some(formula) = &change.formula {
        cell.formula.clone_from(formula);
    }
    if (change.value.is_some() || change.formula.is_some()) && !change.follows {
        cell.kept.clone_from(&change.kept);
    }
    if let Some(style) = change.style {
        cell.style = style;
    } else if new && !cell.is_empty() {
        cell.style = sheet.column_styles.get(&change.column).copied();
    }
    if cell.is_empty() {
        sheet.cells.remove(&key);
    }
}
