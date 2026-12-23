mod cells;
mod follow;
mod layout;
mod looks;
mod table;
mod workbook;

use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use cells::{patch_sheet, whole_sheet};
use document::{Ordered, Unwritable};
use follow::{Moves, follow};
use layout::layout_edits;
use looks::add_looks;
use package::{Edit, Edits, Xml, appended, escape, spliced, tag_name};
use table::Heading;
use workbook::{
    Recalculation, calculation_order_edit, recalculation_edit, tabs_of, workbook_edits,
};

use crate::{
    apply::moves_lines,
    calculate::{calculated, without_results},
    model::{Cell, Change, Model, Sheet, Value},
    read::{self, Words, without_prefix},
};

const SHEET_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

/// Whether lines of a sheet moved since the file was written.
fn has_moved(sheet: &Sheet, since: &[Ordered<Change>]) -> bool {
    let mut edits = since.iter().filter(|ordered| !ordered.from_file());
    edits.any(|ordered| moves_lines(&ordered.change, &sheet.id))
}

fn write_sheet(
    xml: &str,
    sheet: &Sheet,
    moved: bool,
    strings: &[Words],
) -> Result<Option<String>, String> {
    let cells = if moved {
        Some(whole_sheet(xml, sheet)?)
    } else {
        patch_sheet(xml, sheet, strings)?
    };
    let current = cells.as_deref().unwrap_or(xml);
    let edits = layout_edits(current, sheet)?;
    if edits.is_empty() {
        return Ok(cells);
    }
    Ok(Some(spliced(current, edits)))
}

fn new_sheet_xml(sheet: &Sheet) -> Result<String, String> {
    let blank = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><worksheet xmlns="{SHEET_MAIN}"><sheetData/></worksheet>"#
    );
    Ok(write_sheet(&blank, sheet, false, &[])?.unwrap_or(blank))
}

/// Where an element goes that the schema puts before the ones of these names.
fn place_before(root: Xml<'_, '_>, names: &str) -> usize {
    root.children()
        .filter(Xml::is_element)
        .find(|element| {
            names
                .split(' ')
                .any(|name| name == element.tag_name().name())
        })
        .map_or_else(
            || appended(root, String::new()).0.start,
            |element| element.range().start,
        )
}

/// The attribute with this value, also when the element does not have it yet.
fn set_attribute(element: Xml<'_, '_>, name: &str, value: &str) -> Edit {
    let value = escape(value);
    if let Some(attribute) = element.attribute_node(name) {
        return (attribute.range_value(), value);
    }
    let at = element.range().start + 1 + tag_name(element).len();
    (at..at, format!(r#" {name}="{value}""#))
}

fn write_parts(
    mut model: Cow<'_, Model>,
    file: &[u8],
    since: &[Ordered<Change>],
    recalculation: Recalculation,
) -> Result<Option<Vec<u8>>, String> {
    let mut package = Edits::open(file).map_err(|error| error.to_string())?;
    let strings = read::shared_strings(&mut package.package).map_err(|error| error.0)?;
    let tabs = tabs_of(&mut package)?;
    let moves = Moves::since(&model, &tabs, since);
    for Heading { sheet, cell, text } in follow(&moves, &model, &mut package)? {
        let mut sheets = model.to_mut().sheets.iter_mut();
        if let Some(sheet) = sheets.find(|known| known.number == sheet) {
            let heading = sheet.cells.entry(cell).or_default();
            *heading = Cell {
                value: Some(Value::Text(text)),
                style: heading.style,
                ..Cell::default()
            };
        }
    }
    for sheet in model.sheets.iter().filter(|sheet| !sheet.chart) {
        // The workbook gets the sheets that the file lacks.
        let Some(tab) = tabs.iter().find(|tab| tab.number == sheet.number) else {
            continue;
        };
        let xml = without_prefix(package.text(&tab.part)?);
        if let Some(patched) = write_sheet(&xml, sheet, has_moved(sheet, since), &strings)? {
            package.put(&tab.part, patched);
        }
    }
    workbook_edits(&model, &mut package)?;
    calculation_order_edit(&model, &mut package)?;
    recalculation_edit(&mut package, recalculation)?;
    add_looks(&model, &mut package)?;
    package.finish()
}

/// `LibreOffice` ignores `fullCalcOnLoad`, so a timed-out evaluation also strips cached results.
pub(crate) fn write(
    model: &Model,
    file: &[u8],
    since: &[Ordered<Change>],
    time: Duration,
) -> Result<Vec<u8>, Unwritable> {
    let started = Instant::now();
    let (current, recalculation) = match calculated(model, time) {
        Some(calculation) => {
            let mut current = calculation.model;
            if let Cow::Owned(ref mut evaluated) = current
                && let Ok(saved) = read::read(file)
            {
                let left = time.saturating_sub(started.elapsed());
                keep_saved_results(evaluated, &saved, since, left);
            }
            let recalculation = if calculation.every_formula {
                Recalculation::NotAsked
            } else {
                Recalculation::AsTheFileHasIt
            };
            (current, recalculation)
        }
        None => (Cow::Owned(without_results(model)), Recalculation::Asked),
    };
    Ok(write_parts(current, file, since, recalculation)
        .map_err(failed)?
        .unwrap_or_else(|| file.to_vec()))
}

fn keep_saved_results(
    current: &mut Model,
    saved: &Model,
    since: &[Ordered<Change>],
    time: Duration,
) {
    let Some(worked_out) = calculated(saved, time).map(|calculation| calculation.model) else {
        return;
    };
    let sheets = current.sheets.iter_mut();
    for sheet in sheets.filter(|sheet| !has_moved(sheet, since)) {
        let Some(index) = saved
            .sheets
            .iter()
            .position(|known| known.number == sheet.number)
        else {
            continue;
        };
        let (stored, results) = (&saved.sheets[index], &worked_out.sheets[index]);
        for (place, cell) in &mut sheet.cells {
            if let (Some(stored), Some(result)) =
                (stored.cells.get(place), results.cells.get(place))
                && cell.formula.is_some()
                && cell.formula == stored.formula
                && stored.value.is_some()
                && cell.value == result.value
            {
                cell.value.clone_from(&stored.value);
            }
        }
    }
}
