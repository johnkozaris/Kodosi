mod cells;
mod layout;
mod looks;
mod workbook;

use std::{
    borrow::Cow,
    time::{Duration, Instant},
};

use cells::{patch_sheet, whole_sheet};
use document::Unwritable;
use layout::layout_edits;
use looks::add_looks;
use package::{Edits, Xml, appended, spliced};
use workbook::{Recalculation, recalculation_edit, sheet_parts, workbook_edits};

use crate::{
    calculate::{calculated, without_results},
    model::{Model, Sheet},
    read::{self, Words, without_prefix},
};

const SHEET_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

fn write_sheet(xml: &str, sheet: &Sheet, strings: &[Words]) -> Result<Option<String>, String> {
    let cells = if sheet.moved {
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
    Ok(write_sheet(&blank, sheet, &[])?.unwrap_or(blank))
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

fn write_parts(
    model: &Model,
    file: &[u8],
    recalculation: Recalculation,
) -> Result<Option<Vec<u8>>, String> {
    let mut package = Edits::open(file).map_err(|error| error.to_string())?;
    let strings = read::shared_strings(&mut package.package).map_err(|error| error.0)?;
    let saved = sheet_parts(&mut package)?;
    for sheet in model.sheets.iter().filter(|sheet| !sheet.chart) {
        // The workbook gets the sheets that the file lacks.
        let Some(part) = saved.get(&sheet.number) else {
            continue;
        };
        let xml = without_prefix(package.text(part)?);
        if let Some(patched) = write_sheet(&xml, sheet, &strings)? {
            package.put(part, patched);
        }
    }
    workbook_edits(model, &mut package)?;
    recalculation_edit(&mut package, recalculation)?;
    add_looks(model, &mut package)?;
    package.finish()
}

/// `LibreOffice` ignores `fullCalcOnLoad`, so a timed-out evaluation also strips cached results.
pub(crate) fn write(model: &Model, file: &[u8], time: Duration) -> Result<Vec<u8>, Unwritable> {
    let started = Instant::now();
    let (current, recalculation) = match calculated(model, time) {
        Some(calculation) => {
            let mut current = calculation.model;
            if let Cow::Owned(ref mut evaluated) = current
                && let Ok(saved) = read::read(file)
            {
                let left = time.saturating_sub(started.elapsed());
                keep_saved_results(evaluated, &saved, left);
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
    Ok(write_parts(&current, file, recalculation)
        .map_err(failed)?
        .unwrap_or_else(|| file.to_vec()))
}

fn keep_saved_results(current: &mut Model, saved: &Model, time: Duration) {
    let Some(worked_out) = calculated(saved, time).map(|calculation| calculation.model) else {
        return;
    };
    for sheet in current.sheets.iter_mut().filter(|sheet| !sheet.moved) {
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
