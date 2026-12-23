//! A table of a sheet: where it stands, and the names of its columns, which are its headings as well.

use std::{collections::HashSet, iter};

use package::{Edit, Xml, child, children, escape, tag_name};

use super::{
    follow::{Follower, Moves},
    set_attribute,
};
use crate::{
    formula::{Shift, parse_range, range_name},
    model::{Cell, Model, Sheet, Value},
};

/// A heading that has to stand in a cell of a sheet, because Excel looks for the name of a column there.
pub(super) struct Heading {
    pub(super) sheet: u32,
    pub(super) cell: (u32, u32),
    pub(super) text: String,
}

/// The edits to a table. None if nothing of it is left.
pub(super) fn table(
    root: Xml<'_, '_>,
    moves: &Moves<'_>,
    model: &Model,
    sheet: &Sheet,
    headings: &mut Vec<Heading>,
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

    let named: Vec<Named<'_>> = (left..)
        .zip(&order)
        .map(|(column, index)| {
            let cell = sheet.cells.get(&(top, column)).filter(|_| head);
            let old = index.and_then(|index| columns[index].attribute("name"));
            let heading = cell.and_then(heading_of);
            let in_use = heading.is_some() && heading.as_deref() != old;
            Named {
                old,
                stays: old.is_some_and(|old| !in_use || is_mentioned(root, model, old)),
                heading,
            }
        })
        .collect();
    let mut taken: HashSet<String> = named
        .iter()
        .filter(|name| name.stays)
        .filter_map(|name| Some(name.old?.to_uppercase()))
        .collect();
    let ids = columns
        .iter()
        .filter_map(|column| column.attribute("id")?.parse::<u32>().ok());
    let mut last_id = ids.max().unwrap_or(0);
    let mut end = columns.first().map_or(0, |column| column.range().start);
    for ((column, index), named) in (left..).zip(&order).zip(named) {
        let name = named.name(&mut taken);
        if let Some(index) = *index {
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
        }
        let heading = named.heading.as_ref();
        if head && (heading.is_none() || (!named.stays && heading != Some(&name))) {
            headings.push(Heading {
                sheet: sheet.number,
                cell: (top, column),
                text: name.replace(LINE_BREAK, "\n"),
            });
        }
    }
    Some(edits)
}

/// How the name of a column spells a line break of its heading.
const LINE_BREAK: &str = "_x000a_";

struct Named<'a> {
    old: Option<&'a str>,
    /// The heading is the old name, or formulas find the column by it.
    stays: bool,
    heading: Option<String>,
}

impl Named<'_> {
    /// A name that no other column of the table has.
    fn name(&self, taken: &mut HashSet<String>) -> String {
        if let Some(old) = self.old.filter(|_| self.stays) {
            return old.to_owned();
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

fn is_mentioned(root: Xml<'_, '_>, model: &Model, column: &str) -> bool {
    let column = format!("[{column}]");
    let cells = model.sheets.iter().flat_map(|sheet| sheet.cells.values());
    let formulas = cells.filter_map(|cell| cell.formula.as_deref());
    let names = model.names.iter().map(|name| &*name.text);
    let mut texts = formulas.chain(names).chain([root.document().input_text()]);
    texts.any(|text| text.contains(&column))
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
