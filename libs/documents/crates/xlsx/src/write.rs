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
use follow::{Moves, follow, tables};
use layout::layout_edits;
use looks::add_looks;
use package::{Edit, Edits, Xml, appended, escape, spliced, tag_name};
use workbook::{
    Recalculation, calculation_order_edit, recalculation_edit, tabs_of, workbook_edits,
};

use crate::{
    calculate::{Calculation, Gap, calculated, without_results},
    merge::compare,
    model::{Cell, Change, Model, Sheet, Value},
    read::{self, Words, without_prefix},
    table::edit_columns,
};

const SHEET_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

/// Whether lines of a sheet moved since the file was written.
fn has_moved(sheet: &Sheet, since: &[Ordered<Change>]) -> bool {
    let mut edits = since.iter().filter(|ordered| !ordered.from_file());
    edits.any(|ordered| ordered.change.moves_lines(&sheet.id))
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

/// The workbook with the headings that its tables need, and with each column called by the name that it has
/// now: in the file, or where someone has it open.
fn with_headings<'m>(
    model: &'m Model,
    moves: &mut Moves<'_>,
    package: &mut Edits<'_>,
    in_file: bool,
) -> Cow<'m, Model> {
    let found = tables(moves, model, package);
    let mut model = Cow::Borrowed(model);
    for heading in found.headings {
        let mut sheets = model.to_mut().sheets.iter_mut();
        if let Some(sheet) = sheets.find(|known| known.number == heading.sheet) {
            let cell = sheet.cells.entry(heading.cell).or_default();
            *cell = Cell {
                value: Some(Value::Text(heading.text)),
                style: cell.style,
                ..Cell::default()
            };
        }
    }
    let now = found.tables.iter().map(|known| known.table.clone());
    let now: Vec<_> = now.collect();
    if model.tables != now {
        model.to_mut().tables = now;
    }
    (moves.tables, moves.in_file) = (found.tables, in_file && !found.has_others);
    let mut cells = model.sheets.iter().flat_map(|sheet| sheet.cells.values());
    let formulas = cells.by_ref().filter_map(|cell| cell.formula.as_ref());
    let mut texts = formulas.chain(model.names.iter().map(|name| &name.text));
    if !texts.any(|text| text.contains('[')) {
        return model;
    }
    let current = model.to_mut();
    for name in &mut current.names {
        edit_columns(&mut name.text, moves.tables_for(None));
    }
    for sheet in &mut current.sheets {
        for (place, cell) in &mut sheet.cells {
            if let Some(formula) = &mut cell.formula {
                edit_columns(formula, moves.tables_for(Some((&sheet.id, *place))));
            }
        }
    }
    model
}

/// What an open workbook takes over from the file that it was saved in: what the columns of its tables are
/// called there.
pub(crate) fn follow_up(model: &Model, file: &[u8], since: &[Ordered<Change>]) -> Option<Change> {
    let mut package = Edits::open(file).ok()?;
    let tabs = tabs_of(&mut package).ok()?;
    let mut moves = Moves::since(model, &tabs, since);
    let Cow::Owned(followed) = with_headings(model, &mut moves, &mut package, false) else {
        return None;
    };
    let mut changes = compare(model, &followed);
    for change in &mut changes {
        if let Change::Cells { cells, .. } = change {
            for cell in cells {
                cell.follows = matches!(cell.formula, Some(Some(_)));
            }
        }
    }
    (!changes.is_empty()).then_some(Change::Group { changes })
}

fn write_parts(
    model: &Model,
    mut package: Edits<'_>,
    moves: &Moves<'_>,
    since: &[Ordered<Change>],
    recalculation: Recalculation,
) -> Result<Option<Vec<u8>>, String> {
    let strings = read::shared_strings(&mut package.package).map_err(|error| error.0)?;
    follow(moves, model, &mut package)?;
    for sheet in model.sheets.iter().filter(|sheet| !sheet.chart) {
        // The workbook gets the sheets that the file lacks.
        let Some(tab) = moves.tabs.iter().find(|tab| tab.number == sheet.number) else {
            continue;
        };
        let xml = without_prefix(package.text(&tab.part)?);
        if let Some(patched) = write_sheet(&xml, sheet, has_moved(sheet, since), &strings)? {
            package.put(&tab.part, patched);
        }
    }
    workbook_edits(model, &mut package)?;
    calculation_order_edit(model, &mut package)?;
    recalculation_edit(&mut package, recalculation)?;
    add_looks(model, &mut package)?;
    package.finish()
}

/// Whether an edit from here can change the results of formulas.
fn changes_results(since: &[Ordered<Change>]) -> bool {
    let mut here = since.iter().filter(|ordered| !ordered.from_file());
    here.any(|ordered| ordered.change.changes_results())
}

/// The workbook with the results of these changes. It has none when the time runs out, and then the page
/// works them out itself.
pub(crate) fn with_results<'m>(
    model: &'m Model,
    file: impl FnOnce() -> Option<Cow<'m, Model>>,
    since: &[Ordered<Change>],
    time: Duration,
) -> Cow<'m, Model> {
    if !changes_results(since) {
        return Cow::Borrowed(model);
    }
    worked_out(model, file, since, time).map_or_else(
        || Cow::Owned(without_results(model)),
        |calculation| calculation.model,
    )
}

/// A formula whose result is the same as in the file keeps the one that the file has.
fn worked_out<'m, 'f>(
    model: &'m Model,
    file: impl FnOnce() -> Option<Cow<'f, Model>>,
    since: &[Ordered<Change>],
    time: Duration,
) -> Option<Calculation<'m>> {
    let started = Instant::now();
    let mut calculation = calculated(model, time)?;
    if let Cow::Owned(current) = &mut calculation.model
        && let Some(saved) = file()
    {
        let left = time.saturating_sub(started.elapsed());
        keep_saved_results(current, &saved, since, left);
    }
    Some(calculation)
}

/// `LibreOffice` ignores `fullCalcOnLoad`, so a timed-out evaluation also strips cached results.
pub(crate) fn write(
    model: &Model,
    file: &[u8],
    since: &[Ordered<Change>],
    time: Duration,
) -> Result<Vec<u8>, Unwritable> {
    let mut package = Edits::open(file).map_err(failed)?;
    let tabs = tabs_of(&mut package).map_err(failed)?;
    let mut moves = Moves::since(model, &tabs, since);
    let model = with_headings(model, &mut moves, &mut package, true);
    let saved = || read::read(file).ok().map(Cow::Owned);
    let (current, recalculation) = match worked_out(&model, saved, since, time) {
        Some(calculation) => {
            let recalculation = match calculation.gap {
                None => Recalculation::NotAsked,
                Some(Gap::Name) if changes_results(since) => Recalculation::Asked,
                Some(_) => Recalculation::AsTheFileHasIt,
            };
            (calculation.model, recalculation)
        }
        None => (Cow::Owned(without_results(&model)), Recalculation::Asked),
    };
    Ok(write_parts(&current, package, &moves, since, recalculation)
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
