//! A table of a sheet: where it stands, and the names of its columns, which are its headings as well.

use std::{collections::HashSet, iter::repeat_n};

use package::{Edit, Xml, child, children, escape, tag_name};

use super::{
    follow::{Follower, Moves},
    set_attribute,
};
use crate::{
    formula::range_name,
    model::{Cell, Model, Sheet, Value},
    table::{LINE_BREAK, Renamed, Table, order_of, spoken},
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
    pub(super) tables: Vec<Renamed>,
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
    let was = Table::read(root, &sheet.id);
    let (Some(was), Some(list)) = (was, child(root, "tableColumns")) else {
        return Some(Vec::new());
    };
    let before = was.cells;
    let mut followed = was.clone();
    if !moves
        .in_sheet(sheet.number)
        .all(|shift| followed.follow(shift))
    {
        return None;
    }
    // The workbook also knows what came back since the file was written.
    let known = model.tables.iter().find(|table| table.name == was.name);
    let known = known.unwrap_or(&followed);
    let [top, left, mut bottom, right] = known.cells;
    let (head, mut totals) = (known.has_headings, known.has_totals);
    // Excel wants a line between the headings and the totals.
    if bottom - top < u32::from(head) + u32::from(totals) {
        totals = false;
        bottom = bottom.max(top + u32::from(head));
    }
    let now = [top, left, bottom, right];
    let mut edits = Vec::new();
    let mut follower = Follower::new(moves, sheet.number);
    follower.table = moves
        .tables
        .iter()
        .find(|known| known.table.name == was.name);
    if now != before || head != was.has_headings {
        edits.push(set_attribute(root, "ref", &range_name(now)));
        let filter = [top, left, bottom - u32::from(totals), right];
        follower.filter = Some(head.then(|| range_name(filter)).unwrap_or_default());
    }
    for (name, had, stays) in [
        ("headerRowCount", was.has_headings, head),
        ("totalsRowCount", was.has_totals, totals),
    ] {
        if had != stays {
            edits.push(set_attribute(root, name, if stays { "1" } else { "0" }));
        }
    }

    let columns: Vec<Xml<'_, '_>> = children(list, "tableColumn").collect();
    let mut order = order_of(columns.len(), before[1], moves.in_sheet(sheet.number));
    let [_, start, _, end] = followed.cells;
    order.splice(..0, repeat_n(None, start.saturating_sub(left) as usize));
    order.extend(repeat_n(None, right.saturating_sub(end) as usize));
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
    let same = named.iter().filter_map(Named::same);
    let mut taken: HashSet<String> = same.map(str::to_uppercase).collect();
    let old = was.columns.iter().cloned();
    let mut names: Vec<(String, Option<String>)> = old.map(|name| (name, None)).collect();
    let mut now_called = Vec::new();
    let ids = columns
        .iter()
        .filter_map(|column| column.attribute("id")?.parse::<u32>().ok());
    let mut last_id = ids.max().unwrap_or(0);
    let mut end = columns.first().map_or(0, |column| column.range().start);
    for ((column, index), named) in (left..).zip(&order).zip(named) {
        let name = named.name(&mut taken);
        now_called.push(spoken(&name));
        if let Some(index) = *index {
            names[index].1 = Some(spoken(&name));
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
            names.push((spoken(&name), Some(spoken(&name))));
        }
        if head && is_edited && (named.heading.as_ref() != Some(&name) || !named.is_text) {
            found.headings.push(Heading {
                sheet: sheet.number,
                cell: (top, column),
                text: spoken(&name),
            });
        }
    }
    let table = Table {
        cells: now,
        columns: now_called,
        has_headings: head,
        has_totals: totals,
        ..was
    };
    found.tables.push(Renamed { table, names });
    Some(edits)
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
