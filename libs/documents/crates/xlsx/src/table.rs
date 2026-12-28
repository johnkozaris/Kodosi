//! A table of a sheet: where it stands, what its columns are called, and which cells a formula means by them.

use std::{borrow::Cow, fmt::Write as _, iter, mem::take};

use package::{Xml, child, children};
use serde::{Deserialize, Serialize};

use crate::{
    formula::{
        GONE, Shift, bracket_end, is_name_letter, parse_range, quoted_end, range_name, sheet_token,
        word_at,
    },
    model::Model,
};

/// How the name of a column spells a line break of its heading.
pub(crate) const LINE_BREAK: &str = "_x000a_";

/// The name as a cell and a formula have it.
pub(crate) fn spoken(name: &str) -> String {
    name.replace(LINE_BREAK, "\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub(crate) name: String,
    pub(crate) sheet: String,
    pub(crate) cells: [u32; 4],
    /// From the left. One that came in since the last save has no name yet.
    pub(crate) columns: Vec<String>,
    pub(crate) has_headings: bool,
    pub(crate) has_totals: bool,
}

impl Table {
    /// The table that a part of the file describes.
    pub(crate) fn read(root: Xml<'_, '_>, sheet: &str) -> Option<Self> {
        let has = |name: &str, usual: &str| root.attribute(name).unwrap_or(usual) != "0";
        let name = root.attribute("displayName").or(root.attribute("name"));
        let columns = children(child(root, "tableColumns")?, "tableColumn");
        Some(Self {
            name: name.unwrap_or_default().to_owned(),
            sheet: sheet.to_owned(),
            cells: parse_range(root.attribute("ref")?)?,
            columns: columns
                .map(|column| spoken(column.attribute("name").unwrap_or_default()))
                .collect(),
            has_headings: has("headerRowCount", "1"),
            has_totals: has("totalsRowCount", "0"),
        })
    }

    /// Goes along with the lines that come or go. No if nothing of it is left.
    pub(crate) fn follow(&mut self, shift: Shift) -> bool {
        let [top, left, bottom, _] = self.cells;
        if shift.rows {
            self.has_headings &= shift.line(top).is_some();
            self.has_totals &= shift.line(bottom).is_some();
        } else {
            let order = order_of(self.columns.len(), left, iter::once(shift));
            let mut old = take(&mut self.columns);
            let name = |place: Option<usize>| place.map(|place| take(&mut old[place]));
            self.columns = order
                .into_iter()
                .map(name)
                .map(Option::unwrap_or_default)
                .collect();
        }
        let cells = shift.range(self.cells);
        self.cells = cells.unwrap_or(self.cells);
        cells.is_some()
    }

    pub(crate) fn holds(&self, sheet: &str, (row, column): (u32, u32)) -> bool {
        let [top, left, bottom, right] = self.cells;
        self.sheet == sheet && (top..=bottom).contains(&row) && (left..=right).contains(&column)
    }

    /// The cells that a formula in this row means by what it has in brackets. None if there are no such cells.
    fn cells_of(&self, brackets: &[char], row: Option<u32>) -> Option<[u32; 4]> {
        let [top, left, bottom, right] = self.cells;
        let first = top + u32::from(self.has_headings);
        let last = bottom.checked_sub(u32::from(self.has_totals))?;
        let (mut rows, mut columns) = (Vec::new(), Vec::new());
        for piece in pieces(brackets)? {
            let item: String = piece.iter().collect();
            match &*item.trim().to_lowercase() {
                "#all" => rows.push((top, bottom)),
                "#data" => rows.push((first, last)),
                "#headers" if self.has_headings => rows.push((top, top)),
                "#totals" if self.has_totals => rows.push((bottom, bottom)),
                "#this row" | "@" => {
                    let row = row.filter(|row| (first..=last).contains(row))?;
                    rows.push((row, row));
                }
                _ => {
                    let name = unescaped(piece);
                    let mut names = self.columns.iter();
                    let place = names.position(|column| is_same_name(column, &name))?;
                    columns.push(left + u32::try_from(place).ok()?);
                }
            }
        }
        // A single rectangle for just the heading and total would count the data rows too.
        rows.sort_unstable();
        let mut rows = rows.into_iter();
        let (from, mut to) = rows.next().unwrap_or((first, last));
        for (start, end) in rows {
            if start > to + 1 {
                return None;
            }
            to = to.max(end);
        }
        let start = columns.iter().copied().min().unwrap_or(left);
        let end = columns.into_iter().max().unwrap_or(right);
        (from <= to).then_some([from, start, to, end])
    }
}

/// The items and columns in brackets, each without brackets of its own: `[[#All],[Item]:[Note]]`, `[@Amount]`.
fn pieces(brackets: &[char]) -> Option<Vec<&[char]>> {
    let inside = &brackets[1..brackets.len() - 1];
    let (row, names) = inside.split_at(usize::from(inside.first() == Some(&'@')));
    let (mut found, mut index) = (Vec::new(), 0);
    while index < names.len() {
        let start = index;
        index = match names[start] {
            '[' => bracket_end(names, start)?,
            '\'' => start + 2,
            _ => start + 1,
        };
        if names[start] == '[' {
            found.push(&names[start + 1..index - 1]);
        }
    }
    if found.is_empty() {
        found.push(names);
    }
    found.push(row);
    found.retain(|piece| !piece.is_empty());
    Some(found)
}

/// A formula with cells in the place of what it says of tables, for who does not know them. None if it says
/// something that has no cells.
pub(crate) fn with_cells<'f>(
    formula: &'f str,
    model: &Model,
    place: Option<(&str, (u32, u32))>,
) -> Option<Cow<'f, str>> {
    if !formula.contains('[') {
        return Some(Cow::Borrowed(formula));
    }
    let cells = |name: &str, brackets: &[char]| {
        let table = model.tables.iter().find(|table| match place {
            _ if !name.is_empty() => is_same_name(&table.name, name),
            Some((sheet, cell)) => table.holds(sheet, cell),
            None => false,
        })?;
        let cells = table.cells_of(brackets, place.map(|(_, (row, _))| row))?;
        Some(sheet_token(&model.sheet(&table.sheet)?.name) + &range_name(cells))
    };
    map_tables(formula, cells).map(Cow::Owned)
}

/// The columns of a table after lines moved, by the place that they had. None is a new one.
pub(crate) fn order_of(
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

/// A table, and the name that each of its columns has now by the one that formulas use. None for a column
/// that is no more.
#[derive(Debug, Clone)]
pub(crate) struct Renamed {
    pub table: Table,
    pub names: Vec<(String, Option<String>)>,
}

/// The tables that a formula can name, and the one in which it stands itself.
#[derive(Clone, Copy)]
pub(crate) struct Tables<'a> {
    pub all: &'a [Renamed],
    pub own: Option<&'a Renamed>,
    /// Excel takes a file for damaged if a formula names what is not there. In an open workbook such words
    /// stay, because Undo or another heading can make them right again.
    pub in_file: bool,
}

pub(crate) fn edit_columns(formula: &mut String, tables: Tables<'_>) {
    if formula.contains('[')
        && let Some(now) = map_tables(formula, |table, brackets| {
            Some(tables.reference(table, brackets))
        })
    {
        *formula = now;
    }
}

/// Goes through what a formula says of tables: `Table1[Amount]`, or `[Amount]` in the table itself. None if
/// one of them has nothing to stand in its place.
pub(crate) fn map_tables(
    formula: &str,
    change: impl Fn(&str, &[char]) -> Option<String>,
) -> Option<String> {
    let letters: Vec<char> = formula.chars().collect();
    let mut out = String::with_capacity(formula.len());
    let mut index = 0;
    while index < letters.len() {
        let start = index;
        if matches!(letters[start], '"' | '\'') {
            index = quoted_end(&letters, start);
            out.extend(&letters[start..index]);
            continue;
        }
        let (table, open) = word_at(&letters, start);
        if letters.get(open) != Some(&'[') {
            index = open.max(start + 1);
            out.extend(&letters[start..index]);
            continue;
        }
        let Some(end) = bracket_end(&letters, open) else {
            out.extend(&letters[start..]);
            break;
        };
        index = end;
        // What stands beside a `!` belongs to another file, and so does a word behind `[2]`.
        let next = letters.get(index);
        let is_foreign = (start > 0 && letters[start - 1] == '!')
            || next.is_some_and(|next| *next == '!' || (table.is_empty() && is_name_letter(*next)));
        if is_foreign {
            out.extend(&letters[start..index]);
        } else {
            out.push_str(&change(&table, &letters[open..index])?);
        }
    }
    Some(out)
}

pub(crate) fn is_same_name(one: &str, other: &str) -> bool {
    one.trim().to_uppercase() == other.trim().to_uppercase()
}

impl Tables<'_> {
    /// What a formula calls some cells of a table, as it has to say it now: `Table1[Amount]`, or
    /// `[[#Totals],[Amount]:[Note]]` in the table itself.
    fn reference(self, table: &str, brackets: &[char]) -> String {
        let named = self
            .all
            .iter()
            .find(|known| is_same_name(&known.table.name, table));
        let now = match named.or(self.own.filter(|_| table.is_empty())) {
            Some(known) => self.in_brackets(known, brackets),
            None if self.in_file && !table.is_empty() => None,
            None => Some(brackets.iter().collect()),
        };
        now.map_or_else(|| GONE.to_owned(), |now| table.to_owned() + &now)
    }

    /// None if one of the columns is no more.
    fn in_brackets(self, table: &Renamed, brackets: &[char]) -> Option<String> {
        let inside = &brackets[1..brackets.len() - 1];
        let (mut now, mut is_list, mut index) = (String::new(), false, 0);
        while index < inside.len() {
            let start = index;
            index = match inside[start] {
                '[' => bracket_end(inside, start)?,
                '\'' => inside.len().min(start + 2),
                _ => start + 1,
            };
            if inside[start] == '[' {
                is_list = true;
                let name = self.column(table, &inside[start + 1..index - 1])?;
                let _ = write!(now, "[{name}]");
            } else {
                now.extend(&inside[start..index]);
            }
        }
        if is_list {
            return Some(format!("[{now}]"));
        }
        // `[Amount]`, or `[@Amount]` for the one in the same row. Only a name with signs needs more brackets.
        let (row, spelled) = inside.split_at(usize::from(inside.first() == Some(&'@')));
        let name = self.column(table, spelled)?;
        let row = if row.is_empty() { "" } else { "@" };
        let is_plain = name.chars().all(|c| c.is_alphanumeric() || c == ' ');
        if is_plain || name.chars().eq(spelled.iter().copied()) {
            return Some(format!("[{row}{name}]"));
        }
        Some(format!("[{row}[{name}]]"))
    }

    /// The name of a column as a formula has to spell it now. None if the column is no more.
    fn column(self, table: &Renamed, spelled: &[char]) -> Option<String> {
        let same = || Some(spelled.iter().collect());
        // Such as `#Totals` or `#This Row`.
        if spelled.first().is_none_or(|first| *first == '#') {
            return same();
        }
        let name = unescaped(spelled);
        let columns = || table.names.iter();
        let known = || columns().filter(|(old, _)| is_same_name(old, &name));
        if let Some((old, now)) = known().find_map(|(old, now)| Some((old, now.as_ref()?))) {
            let is_sign = |letter: &char| matches!(letter, '[' | ']' | '#' | '\'');
            let spell = |letter| is_sign(&letter).then_some('\'').into_iter().chain([letter]);
            return if now == old {
                same()
            } else {
                Some(now.chars().flat_map(spell).collect())
            };
        }
        let is_used =
            columns().any(|(_, now)| now.as_ref().is_some_and(|now| is_same_name(now, &name)));
        match (known().next().is_some(), is_used) {
            // Another column has the name that this one had.
            (true, true) => None,
            (false, true) => same(),
            _ => same().filter(|_| !self.in_file),
        }
    }
}

/// The name of a column, which a formula spells with a quote before each sign that means something there.
pub(crate) fn unescaped(spelled: &[char]) -> String {
    let mut letters = spelled.iter();
    let mut name = String::new();
    while let Some(letter) = letters.next() {
        name.extend(if *letter == '\'' {
            letters.next()
        } else {
            Some(letter)
        });
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reference_to_a_table_follows_its_columns_and_no_other_word_does() {
        let column = |old: &str, now: Option<&str>| (old.to_owned(), now.map(str::to_owned));
        let sales = Renamed {
            table: Table {
                name: "Sales".to_owned(),
                sheet: "1".to_owned(),
                cells: [0, 0, 9, 3],
                columns: Vec::new(),
                has_headings: true,
                has_totals: false,
            },
            names: vec![
                column("2025", Some("2026")),
                column("2024", Some("2025")),
                column("It's [#1]", Some("a.b")),
                column("Gone", None),
                column("Taken", None),
                column("First\nLine", Some("Taken")),
            ],
        };
        let edited = |formula: &str, own: bool, in_file: bool| {
            let mut formula = formula.to_owned();
            let all = std::slice::from_ref(&sales);
            let own = own.then_some(&sales);
            edit_columns(&mut formula, Tables { all, own, in_file });
            formula
        };
        for (formula, own, expected) in [
            (
                "SUM(sales[2025])-Sales[ 2024 ]",
                false,
                "SUM(sales[2026])-Sales[2025]",
            ),
            (
                "Sales[[#This Row],[2024]:[2025]]",
                false,
                "Sales[[#This Row],[2025]:[2026]]",
            ),
            (
                "Sales[It''s '['#1']]&Sales[@[2024]]",
                false,
                "Sales[[a.b]]&Sales[@[2025]]",
            ),
            (
                "Sales[@2024]+ROWS(Sales[])+Sales[#All]",
                false,
                "Sales[@2025]+ROWS(Sales[])+Sales[#All]",
            ),
            ("SUM(Sales[First\nLine])", false, "SUM(Sales[Taken])"),
            ("[2024]*[@2025]", true, "[2025]*[@2026]"),
            ("[2024]*A1", false, "[2024]*A1"),
            (
                "\"Sales[2024]\"&'Sales[2024]'!A1&[2024]!Sales[2024]&[2024]Data!A1&Book.xlsx!Sales[2024]",
                true,
                "\"Sales[2024]\"&'Sales[2024]'!A1&[2024]!Sales[2024]&[2024]Data!A1&Book.xlsx!Sales[2024]",
            ),
        ] {
            assert_eq!(edited(formula, own, true), expected);
            assert_eq!(edited(formula, own, false), expected);
        }
        // Nobody closed the bracket.
        for formula in ["SUM(Sales[", "Sales[[2024]", "Sales[2024", "Sales[2024']"] {
            for in_file in [false, true] {
                assert_eq!(edited(formula, false, in_file), formula);
            }
        }
        for (formula, open, in_file) in [
            ("SUM(Sales[Gone])", "SUM(Sales[Gone])", "SUM(#REF!)"),
            ("Sales[[2024]:[Gone]]", "Sales[[2025]:[Gone]]", "#REF!"),
            ("SUM(Sales[Taken])", "SUM(#REF!)", "SUM(#REF!)"),
            ("SUM(Sales[2026])", "SUM(Sales[2026])", "SUM(Sales[2026])"),
            ("SUM(Sales[Misspelt])", "SUM(Sales[Misspelt])", "SUM(#REF!)"),
            ("SUM(Nowhere[2024])", "SUM(Nowhere[2024])", "SUM(#REF!)"),
        ] {
            assert_eq!(edited(formula, false, false), open);
            assert_eq!(edited(formula, false, true), in_file);
        }
    }
}
