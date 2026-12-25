use std::collections::{BTreeMap, BTreeSet, HashSet};

use document::Ordered;

use crate::{
    model::{Cell, CellChange, Change, Frozen, Look, Model, Sheet, SheetSource, Value},
    ops,
};

fn styles_safe(base: &Model, live: &Model, outside: &Model) -> bool {
    let changed = |id: u32| {
        let slot = id as usize;
        slot < base.looks.len() && base.looks.get(slot) != outside.looks.get(slot)
    };
    for sheet in &live.sheets {
        let saved = base.sheet(&sheet.id);
        for (key, cell) in &sheet.cells {
            if cell.style.is_some_and(changed)
                && cell.style
                    != saved
                        .and_then(|s| s.cells.get(key))
                        .and_then(|cell| cell.style)
            {
                return false;
            }
        }
        for (column, index) in &sheet.column_styles {
            if changed(*index) && saved.and_then(|s| s.column_styles.get(column)) != Some(index) {
                return false;
            }
        }
    }
    true
}

fn changes_tab(change: &Change) -> bool {
    matches!(
        change,
        Change::RenameSheet { .. } | Change::RemoveSheet { .. }
    )
}

fn has_formula(change: &Change) -> bool {
    matches!(change, Change::Cells { cells, .. } if cells.iter().any(|cell| matches!(cell.formula, Some(Some(_)))))
}

/// What a change sets in the layout of a sheet: which sheet, what of it, and on which line.
fn layout_of(change: &Change) -> Vec<(&str, &'static str, u32)> {
    fn lines<'a, V>(
        sheet: &'a str,
        what: &'static str,
        lines: &BTreeMap<u32, V>,
    ) -> impl Iterator<Item = (&'a str, &'static str, u32)> {
        lines.keys().map(move |line| (sheet, what, *line))
    }
    match change {
        Change::Size {
            sheet,
            widths,
            heights,
        } => lines(sheet, "width", widths)
            .chain(lines(sheet, "height", heights))
            .collect(),
        Change::Hidden {
            sheet,
            rows,
            columns,
        } => lines(sheet, "hidden row", rows)
            .chain(lines(sheet, "hidden column", columns))
            .collect(),
        Change::Freeze { sheet, .. } => vec![(sheet, "frozen", 0)],
        _ => Vec::new(),
    }
}

/// What people changed here since a program read the file.
#[derive(Default)]
struct LocalEdits<'a> {
    targets: ops::Targets<'a>,
    layout: HashSet<(&'a str, &'static str, u32)>,
    sheets: HashSet<&'a str>,
    /// An address in these sheets means something else than it did for the program.
    moved: HashSet<&'a str>,
    has_tab_edit: bool,
    has_formula: bool,
    has_number: bool,
}

impl<'a> LocalEdits<'a> {
    fn add(&mut self, change: &'a Change) {
        if let Change::Group { changes } = change {
            changes.iter().for_each(|inner| self.add(inner));
            return;
        }
        self.has_tab_edit |= change.is_tab_edit();
        self.has_formula |= has_formula(change);
        self.has_number |= matches!(change, Change::Cells { cells, .. }
            if cells.iter().any(|cell| matches!(cell.value, Some(Some(Value::Number(_))))));
        self.sheets.extend(change.sheet());
        if change.shift().is_some() || changes_tab(change) {
            self.moved.extend(change.sheet());
        }
        self.layout.extend(layout_of(change));
        self.targets.add(change, true);
    }

    fn conflicts(&self, change: &Change) -> bool {
        if let Change::Group { changes } = change {
            return changes.iter().any(|inner| self.conflicts(inner));
        }
        let within =
            |sheets: &HashSet<&str>| change.sheet().is_some_and(|sheet| sheets.contains(sheet));
        if (change.is_tab_edit() && self.has_tab_edit)
            || (changes_tab(change) && (self.has_formula || within(&self.sheets)))
            || (has_formula(change) && !self.moved.is_empty())
            || within(&self.moved)
        {
            return true;
        }
        match change {
            Change::Workbook { names, tables, .. } => {
                let named = names.is_some() || tables.is_some();
                self.has_tab_edit || (named && !self.moved.is_empty())
            }
            // Excel stores dates as numbers relative to the workbook calendar.
            Change::DateSystem { .. } => self.has_number || self.has_formula,
            _ => {
                layout_of(change)
                    .iter()
                    .any(|set| self.layout.contains(set))
                    || self.targets.overlap(change).is_some()
            }
        }
    }
}

pub(crate) fn can_merge(
    base: &Model,
    live: &Model,
    outside: &Model,
    changes: &[Change],
    since: &[Ordered<Change>],
) -> bool {
    if !outside.looks.starts_with(&base.looks) && !styles_safe(base, live, outside) {
        return false;
    }
    let mut local = LocalEdits::default();
    for ordered in since {
        if !ordered.from_file() {
            local.add(&ordered.change);
        }
    }
    !changes.iter().any(|change| local.conflicts(change))
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let mut changes = Vec::new();
    if from.dates_from_1904 != to.dates_from_1904 {
        changes.push(Change::DateSystem {
            date1904: to.dates_from_1904,
        });
    }
    let first = from
        .looks
        .iter()
        .zip(&to.looks)
        .take_while(|(a, b)| a == b)
        .count();
    if first != from.looks.len() || first != to.looks.len() {
        changes.push(Change::Styles {
            first,
            end: from.looks.len(),
            looks: to.looks[first..].to_vec(),
        });
    }
    let mut tabs = Vec::new();
    for (index, sheet) in to.sheets.iter().enumerate() {
        let blank = Sheet::default();
        let old = if let Some(old) = from.sheet(&sheet.id) {
            if old.name != sheet.name {
                tabs.push(Change::RenameSheet {
                    sheet: sheet.id.clone(),
                    name: sheet.name.clone(),
                });
            }
            old
        } else {
            tabs.push(Change::AddSheet {
                id: sheet.id.clone(),
                name: sheet.name.clone(),
                index: Some(index),
                source: Some(SheetSource {
                    number: sheet.number,
                    chart: sheet.chart,
                }),
            });
            &blank
        };
        changes.extend(column_changes((old, from), (sheet, to)));
        changes.extend(cells_change(old, sheet));
        changes.extend(layout_changes(old, sheet));
    }
    for sheet in &from.sheets {
        if to.sheet(&sheet.id).is_none() {
            tabs.push(Change::RemoveSheet {
                sheet: sheet.id.clone(),
            });
        }
    }
    if tabs.len() > 1 {
        changes.insert(0, Change::Group { changes: tabs });
    } else if let Some(tab) = tabs.pop() {
        changes.insert(0, tab);
    }
    // Names use sheet numbers here, so import them after tab additions and removals.
    let order = from
        .sheets
        .iter()
        .map(|s| s.number)
        .ne(to.sheets.iter().map(|s| s.number));
    let names = from.names != to.names;
    let tables = from.tables != to.tables;
    if order || names || tables {
        changes.push(Change::Workbook {
            order: order.then(|| to.sheets.iter().map(|s| s.number).collect()),
            names: names.then(|| to.names.clone()),
            tables: tables.then(|| to.tables.clone()),
        });
    }
    changes
}

/// The columns whose look changed. Each side says the look of a column by its place in its own list.
fn column_changes((old, from): (&Sheet, &Model), (new, to): (&Sheet, &Model)) -> Vec<Change> {
    fn look<'a>(sheet: &Sheet, model: &'a Model, column: u32) -> Option<&'a Look> {
        let index = sheet.column_styles.get(&column)?;
        model.looks.get(*index as usize)
    }
    let columns: BTreeSet<u32> = [old, new]
        .iter()
        .flat_map(|sheet| sheet.column_styles.keys().copied())
        .collect();
    columns
        .into_iter()
        .filter(|column| look(new, to, *column) != look(old, from, *column))
        .map(|column| Change::ColumnStyle {
            sheet: new.id.clone(),
            column,
            look: look(new, to, column).cloned(),
            style: None,
        })
        .collect()
}

fn sizes_change(old: &BTreeMap<u32, f64>, new: &BTreeMap<u32, f64>) -> BTreeMap<u32, Option<f64>> {
    old.keys()
        .chain(new.keys())
        .filter(|line| old.get(line) != new.get(line))
        .map(|line| (*line, new.get(line).copied()))
        .collect()
}

fn layout_changes(old: &Sheet, new: &Sheet) -> Vec<Change> {
    let mut changes = Vec::new();
    let widths = sizes_change(&old.widths, &new.widths);
    let heights = sizes_change(&old.heights, &new.heights);
    if !widths.is_empty() || !heights.is_empty() {
        changes.push(Change::Size {
            sheet: new.id.clone(),
            widths,
            heights,
        });
    }
    let others = |from: &[[u32; 4]], to: &[[u32; 4]]| -> Vec<[u32; 4]> {
        from.iter()
            .filter(|merge| !to.contains(merge))
            .copied()
            .collect()
    };
    let add = others(&new.merges, &old.merges);
    let remove = others(&old.merges, &new.merges);
    if !add.is_empty() || !remove.is_empty() {
        changes.push(Change::Merges {
            sheet: new.id.clone(),
            add,
            remove,
        });
    }
    let rows = hidden_change(&old.hidden_rows, &new.hidden_rows);
    let columns = hidden_change(&old.hidden_columns, &new.hidden_columns);
    if !rows.is_empty() || !columns.is_empty() {
        changes.push(Change::Hidden {
            sheet: new.id.clone(),
            rows,
            columns,
        });
    }
    if old.frozen != new.frozen {
        let Frozen {
            top,
            left,
            rows,
            columns,
        } = new.frozen;
        changes.push(Change::Freeze {
            sheet: new.id.clone(),
            top,
            left,
            rows,
            columns,
        });
    }
    changes
}

fn hidden_change(old: &BTreeSet<u32>, new: &BTreeSet<u32>) -> BTreeMap<u32, bool> {
    old.symmetric_difference(new)
        .map(|line| (*line, new.contains(line)))
        .collect()
}

fn cells_change(old: &Sheet, new: &Sheet) -> Option<Change> {
    let keys: BTreeSet<(u32, u32)> = old.cells.keys().chain(new.cells.keys()).copied().collect();
    let mut cells = Vec::new();
    for key in keys {
        let (before, after) = (old.cells.get(&key), new.cells.get(&key));
        if before == after {
            continue;
        }
        let empty = Cell::default();
        let before = before.unwrap_or(&empty);
        let after = after.unwrap_or(&empty);
        let formula_changed = before.formula != after.formula;
        cells.push(CellChange {
            row: key.0,
            column: key.1,
            value: (formula_changed
                || before.value != after.value
                || before.iso_date != after.iso_date)
                .then(|| after.value.clone()),
            iso_date: after.iso_date,
            formula: formula_changed.then(|| after.formula.clone()),
            style: (before.style != after.style).then_some(after.style),
            look: None,
            follows: false,
            kept: after.kept.clone(),
        });
    }
    (!cells.is_empty()).then(|| Change::Cells {
        sheet: new.id.clone(),
        cells,
    })
}
