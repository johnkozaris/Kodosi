//! What an edit may ask for, before any of it is made.

use std::collections::{BTreeMap, HashSet};

use document::Refused;

use crate::{
    formula::{MOST_COLUMNS, MOST_ROWS},
    model::{Change, Model, Sheet},
};

pub(super) fn no_sheet(id: &str) -> Refused {
    Refused::Invalid(format!("There is no sheet {id}."))
}

pub(super) fn not_there() -> Refused {
    Refused::Invalid("Those rows or columns are not there.".to_owned())
}

pub(super) fn within(lines: impl IntoIterator<Item = u32>, rows: bool) -> Result<(), Refused> {
    let most = if rows { MOST_ROWS } else { MOST_COLUMNS };
    if lines.into_iter().any(|line| line >= most) {
        return Err(not_there());
    }
    Ok(())
}

pub(super) fn sheet_with_cells<'m>(
    sheets: &'m mut [Sheet],
    id: &str,
) -> Result<&'m mut Sheet, Refused> {
    let sheet = sheets
        .iter_mut()
        .find(|sheet| sheet.id == id)
        .ok_or_else(|| no_sheet(id))?;
    if sheet.chart {
        return Err(Refused::Invalid(format!(
            "The sheet {} is a chart and has no cells.",
            sheet.name
        )));
    }
    Ok(sheet)
}

pub(crate) fn submission(model: &Model, change: &Change) -> Result<(), String> {
    let mut edited = BTreeMap::new();
    tab_edits(change, &mut edited)?;
    if edited.is_empty() {
        return Ok(());
    }
    let mut taken: HashSet<_> = model
        .sheets
        .iter()
        .filter(|s| !edited.contains_key(s.id.as_str()))
        .map(|s| s.name.to_uppercase())
        .collect();
    for name in edited.into_values().flatten() {
        if !taken.insert(name.to_uppercase()) {
            return Err(format!("The sheet {name} is there already."));
        }
    }
    Ok(())
}

fn tab_edits<'a>(
    change: &'a Change,
    names: &mut BTreeMap<&'a str, Option<&'a str>>,
) -> Result<(), String> {
    match change {
        Change::Workbook { .. } | Change::DateSystem { .. } | Change::Styles { .. } => {
            return Err(
                "Only the workbook can replace its tab order, names, date system or styles.".into(),
            );
        }
        Change::Cells { cells, .. } if cells.iter().any(|cell| cell.iso_date) => {
            return Err("Only the workbook can supply an ISO date cell.".into());
        }
        Change::AddSheet {
            source: Some(_), ..
        } => {
            return Err("Only the workbook can supply a worksheet part.".into());
        }
        Change::AddSheet { id, name, .. } | Change::RenameSheet { sheet: id, name } => {
            valid_name(name)?;
            names.insert(id, Some(name));
        }
        Change::RemoveSheet { sheet } => {
            names.insert(sheet, None);
        }
        Change::Group { changes } => {
            for change in changes {
                tab_edits(change, names)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn valid_name(name: &str) -> Result<(), String> {
    if name.trim().is_empty()
        || name.encode_utf16().count() > 31
        || name.starts_with('\'')
        || name.ends_with('\'')
        || name.contains([':', '/', '\\', '?', '*', '[', ']'])
        || name.chars().any(char::is_control)
        || name.eq_ignore_ascii_case("History")
    {
        return Err("Choose a valid Excel sheet name of up to 31 characters.".into());
    }
    Ok(())
}

pub(super) fn whole_columns([top, _, bottom, _]: [u32; 4]) -> bool {
    top == 0 && bottom == MOST_ROWS - 1
}

fn check_range([top, left, bottom, right]: [u32; 4]) -> Result<(), Refused> {
    if top > bottom || left > right || bottom >= MOST_ROWS || right >= MOST_COLUMNS {
        return Err(not_there());
    }
    Ok(())
}

pub(super) fn check_ranges(
    change: &Change,
    remaining: &mut u32,
    styles: usize,
) -> Result<(), Refused> {
    match change {
        Change::Cells { cells, .. }
            if cells.iter().any(|cell| {
                cell.look.is_none() && cell.style.flatten().is_some_and(|id| id as usize >= styles)
            }) =>
        {
            return Err(Refused::Invalid(
                "The cell refers to a missing style.".into(),
            ));
        }
        Change::Size {
            widths, heights, ..
        } => {
            within(widths.keys().copied(), false)?;
            within(heights.keys().copied(), true)?;
        }
        Change::Merges { add, remove, .. } => {
            for range in add.iter().chain(remove) {
                check_range(*range)?;
            }
        }
        Change::Clear { range, .. } | Change::Format { range, .. } => {
            check_range(*range)?;
            let [top, left, bottom, right] = *range;
            if matches!(change, Change::Format { .. }) && !whole_columns(*range) {
                *remaining = (bottom - top + 1)
                    .checked_mul(right - left + 1)
                    .and_then(|area| remaining.checked_sub(area))
                    .ok_or_else(|| {
                        Refused::Invalid(format!("Format whole columns or at most {MOST_ROWS} individual cells at a time."))
                    })?;
            }
        }
        Change::Group { changes } => {
            for inner in changes {
                check_ranges(inner, remaining, styles)?;
            }
        }
        _ => {}
    }
    Ok(())
}
