//! A table of a sheet: where it stands, and the names of its columns, which are its headings as well.

use std::{collections::HashSet, iter};

use package::{Edit, Xml, child, children, escape, tag_name};

use super::{
    follow::{Follower, Moves},
    set_attribute,
};
use crate::{
    formula::{Shift, Table, parse_range, range_name},
    model::{Cell, Model, Sheet, Value},
};

/// A heading that has to stand in a cell of a sheet, because Excel looks for the name of a column there.
pub(super) struct Heading {
    pub(super) sheet: u32,
    pub(super) cell: (u32, u32),
    pub(super) text: String,
}

/// What the tables of a workbook mean for its cells.
#[derive(Default)]
pub(super) struct Found {
    pub(super) headings: Vec<Heading>,
    pub(super) tables: Vec<Table>,
    /// There are tables that nobody here can read.
    pub(super) has_others: bool,
}

/// The edits to a table. None if nothing of it is left.
pub(super) fn table(
    root: Xml<'_, '_>,
    moves: &Moves<'_>,
    model: &Model,
    sheet: &Sheet,
    found: &mut Found,
) -> Option<Vec<Edit>> {
    let before = root.attribute("ref").and_then(parse_range);
    let (Some(before), Some(list)) = (before, child(root, "tableColumns")) else {
        return Some(Vec::new());
    };
    let mut shifts = moves.in_sheet(sheet.number);
    let [top, left, mut bottom, right] =
        shifts.try_fold(before, |range, shift| shift.range(range))?;
    let has = |name: &str, usual: &str| root.attribute(name).unwrap_or(usual) != "0";
    let stays = |line: u32| moves.line(sheet.number, true, line).is_some();
    let (had_head, had_totals) = (has("headerRowCount", "1"), has("totalsRowCount", "0"));
    let head = had_head && stays(before[0]);
    let mut totals = had_totals && stays(before[2]);
    // Excel wants a line between the headings and the totals.
    if bottom - top < u32::from(head) + u32::from(totals) {
        totals = false;
        bottom = bottom.max(top + u32::from(head));
    }
    let now = [top, left, bottom, right];
    let mut edits = Vec::new();
    let mut follower = Follower::new(moves, sheet.number);
    let called = root.attribute("displayName").or(root.attribute("name"));
    let called = called.unwrap_or_default();
    follower.table = moves.tables.iter().find(|table| table.name == called);
    if now != before || head != had_head {
        edits.push(set_attribute(root, "ref", &range_name(now)));
        let filter = [top, left, bottom - u32::from(totals), right];
        follower.filter = Some(head.then(|| range_name(filter)).unwrap_or_default());
    }
    for (name, had, stays) in [
        ("headerRowCount", had_head, head),
        ("totalsRowCount", had_totals, totals),
    ] {
        if had && !stays {
            edits.push(set_attribute(root, name, "0"));
        }
    }

    let columns: Vec<Xml<'_, '_>> = children(list, "tableColumn").collect();
    let order = order_of(columns.len(), before[1], moves.in_sheet(sheet.number));
    follower.gone = columns
        .iter()
        .enumerate()
        .filter(|(index, _)| !order.contains(&Some(*index)))
        .filter_map(|(_, column)| column.attribute("id").map(str::to_owned))
        .collect();
    edits.extend(follower.through(root)?);
    if order.len() != columns.len() {
        edits.push(set_attribute(list, "count", &order.len().to_string()));
    }

    let is_edited = moves.edited.contains(&sheet.number);
    let named: Vec<Named<'_>> = (left..)
        .zip(&order)
        .map(|(column, index)| {
            let cell = sheet
                .cells
                .get(&(top, column))
                .filter(|_| head && is_edited);
            Named {
                old: index.and_then(|index| columns[index].attribute("name")),
                heading: cell.and_then(heading_of),
                is_text: !cell.is_some_and(|cell| is_plain_number(model, cell)),
            }
        })
        .collect();
    let names = named.iter().filter_map(Named::same);
    let mut taken: HashSet<String> = names.map(str::to_uppercase).collect();
    let mut called_now: Vec<(String, Option<String>)> = columns
        .iter()
        .map(|column| (spoken(column.attribute("name").unwrap_or_default()), None))
        .collect();
    let ids = columns
        .iter()
        .filter_map(|column| column.attribute("id")?.parse::<u32>().ok());
    let mut last_id = ids.max().unwrap_or(0);
    let mut end = columns.first().map_or(0, |column| column.range().start);
    for ((column, index), named) in (left..).zip(&order).zip(named) {
        let name = named.name(&mut taken);
        if let Some(index) = *index {
            called_now[index].1 = Some(spoken(&name));
            let node = columns[index];
            if named.old != Some(&name) {
                edits.push(set_attribute(node, "name", &name));
            }
            end = node.range().end;
        } else {
            last_id += 1;
            let tag = tag_name(list);
            let tag = tag.strip_suffix('s').unwrap_or(tag);
            let new = format!(r#"<{tag} id="{last_id}" name="{}"/>"#, escape(&name));
            edits.push((end..end, new));
            called_now.push((spoken(&name), Some(spoken(&name))));
        }
        if head && is_edited && (named.heading.as_ref() != Some(&name) || !named.is_text) {
            found.headings.push(Heading {
                sheet: sheet.number,
                cell: (top, column),
                text: spoken(&name),
            });
        }
    }
    found.tables.push(Table {
        name: called.to_owned(),
        sheet: sheet.number,
        cells: now,
        columns: called_now,
    });
    Some(edits)
}

/// How the name of a column spells a line break of its heading.
const LINE_BREAK: &str = "_x000a_";

/// The name as a cell and a formula have it.
fn spoken(name: &str) -> String {
    name.replace(LINE_BREAK, "\n")
}

struct Named<'a> {
    old: Option<&'a str>,
    heading: Option<String>,
    is_text: bool,
}

impl<'a> Named<'a> {
    /// The old name, unless the heading is another one.
    fn same(&self) -> Option<&'a str> {
        let heading = self.heading.as_deref();
        self.old
            .filter(|old| heading.is_none_or(|heading| heading == *old))
    }

    /// A name that no other column of the table has.
    fn name(&self, taken: &mut HashSet<String>) -> String {
        if let Some(same) = self.same() {
            return same.to_owned();
        }
        let heading = self.heading.as_deref().or(self.old);
        let mut name = heading.unwrap_or("Column1").to_owned();
        let mut number = 2;
        while !taken.insert(name.to_uppercase()) {
            name = format!("{}{number}", heading.unwrap_or("Column"));
            number += 1;
        }
        name
    }
}

fn heading_of(cell: &Cell) -> Option<String> {
    let text = match cell.value.as_ref()? {
        Value::Text(text) => text.replace("\r\n", "\n").replace('\n', LINE_BREAK),
        Value::Number(number) => number.to_string(),
        Value::Bool(on) => on.to_string().to_uppercase(),
        Value::Error { error } => error.clone(),
    };
    Some(text).filter(|text| !text.is_empty())
}

/// Whether a heading is a number that looks the same as text. Excel wants text for every heading.
fn is_plain_number(model: &Model, cell: &Cell) -> bool {
    let look = cell.style.and_then(|style| model.looks.get(style as usize));
    let format = look.and_then(|look| look.number_format.as_deref());
    matches!(cell.value, Some(Value::Number(_)))
        && cell.formula.is_none()
        && format.is_none_or(|format| format == "General")
}

/// The columns of a table after lines moved, by the place that they had. None is a new one.
fn order_of(
    columns: usize,
    mut first: u32,
    shifts: impl Iterator<Item = Shift>,
) -> Vec<Option<usize>> {
    let mut order: Vec<_> = (0..columns).map(Some).collect();
    for shift in shifts.filter(|shift| !shift.rows) {
        let lines = shift.count.unsigned_abs();
        let place = |line: u32| (line.saturating_sub(first) as usize).min(order.len());
        let at = place(shift.at);
        if shift.count < 0 {
            let end = place(shift.at + lines);
            order.drain(at..end);
            first = shift.line(first).unwrap_or(shift.at);
        } else if shift.at <= first {
            first += lines;
        } else if at < order.len() {
            order.splice(at..at, iter::repeat_n(None, lines as usize));
        }
    }
    order
}
