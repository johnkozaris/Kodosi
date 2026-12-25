//! What else in the file says where cells are: tables, notes, pictures, charts, rules and breaks. It goes
//! where the cells go when lines move, and calls each sheet by the name that it has now.

use std::{collections::HashSet, ops::Range};

use document::Ordered;
use package::{Edit, Edits, Xml, child, escape, relation_id, spliced};
use roxmltree::Document;

use super::{
    table::{Found, table},
    workbook::Tab,
};
use crate::{
    formula::{
        SheetEdits, Shift, Table, Tables, edit_columns, edit_sheets, parse_range, range_name,
        shift_formula,
    },
    model::{Change, Model},
};

/// The attributes that hold ranges of the sheet to which an element belongs.
const RANGES: [(&str, &str); 12] = [
    ("autoFilter", "ref"),
    ("cellWatch", "r"),
    ("comment", "ref"),
    ("conditionalFormatting", "sqref"),
    ("dataValidation", "sqref"),
    ("hyperlink", "ref"),
    ("ignoredError", "sqref"),
    ("inputCells", "r"),
    ("protectedRange", "sqref"),
    ("sortCondition", "ref"),
    ("sortState", "ref"),
    ("threadedComment", "ref"),
];

/// The attributes and the elements that hold a formula.
const FORMULAS_IN: [(&str, &str); 6] = [
    ("controlPr", "linkedCell"),
    ("controlPr", "listFillRange"),
    ("formControlPr", "fmlaLink"),
    ("formControlPr", "fmlaRange"),
    ("formControlPr", "fmlaTxbx"),
    ("sp", "textlink"),
];
const FORMULAS: [&str; 10] = [
    "FmlaLink",
    "FmlaPict",
    "FmlaRange",
    "FmlaTxbx",
    "calculatedColumnFormula",
    "f",
    "formula",
    "formula1",
    "formula2",
    "totalsRowFormula",
];

/// Elements that take the one around them along when they go, and lists that go with their last entry.
const WITH_PARENT: [&str; 3] = ["ClientData", "sparklines", "sqref"];
const LISTS: [&str; 13] = [
    "cellWatches",
    "colBreaks",
    "conditionalFormattings",
    "dataValidations",
    "ext",
    "extLst",
    "hyperlinks",
    "ignoredErrors",
    "protectedRanges",
    "rowBreaks",
    "sparklineGroups",
    "sparklines",
    "tableParts",
];

/// The parts that say where cells are, by the end of their relationship.
const KINDS: [&str; 10] = [
    "chart",
    "chartEx",
    "comments",
    "ctrlProp",
    "drawing",
    "pivotCacheDefinition",
    "pivotTable",
    "table",
    "threadedComment",
    "vmlDrawing",
];

/// What happened to the sheets since the file was written.
pub(super) struct Moves<'a> {
    pub(super) tabs: &'a [Tab],
    lines: Vec<(&'a Tab, Shift)>,
    names: SheetEdits,
    pub(super) edited: HashSet<u32>,
    pub(super) tables: Vec<Table>,
    /// Whether formulas may name only what these tables have.
    pub(super) in_file: bool,
}

impl<'a> Moves<'a> {
    pub(super) fn since(model: &Model, tabs: &'a [Tab], since: &[Ordered<Change>]) -> Self {
        let names = tabs
            .iter()
            .filter_map(|tab| {
                let sheet = model.sheets.iter().find(|sheet| sheet.number == tab.number);
                let name = sheet.map(|sheet| sheet.name.clone());
                (name.as_ref() != Some(&tab.name)).then(|| (tab.name.to_uppercase(), name))
            })
            .collect();
        let mut moves = Self {
            tabs,
            lines: Vec::new(),
            names,
            edited: HashSet::new(),
            tables: Vec::new(),
            in_file: false,
        };
        for ordered in since.iter().filter(|ordered| !ordered.from_file()) {
            moves.add(model, &ordered.change);
        }
        moves
    }

    fn add(&mut self, model: &Model, change: &Change) {
        if let Change::Group { changes } = change {
            for inner in changes {
                self.add(model, inner);
            }
            return;
        }
        let sheet = change.sheet().and_then(|id| model.sheet(id));
        let tab = sheet.and_then(|sheet| self.tabs.iter().find(|tab| tab.number == sheet.number));
        let Some(tab) = tab else {
            return;
        };
        self.edited.insert(tab.number);
        if let Some((_, shift)) = change.shift() {
            self.lines.push((tab, shift));
        }
    }

    fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.names.is_empty() && !self.has_renamed_columns()
    }

    fn has_renamed_columns(&self) -> bool {
        let mut columns = self.tables.iter().flat_map(|table| &table.columns);
        columns.any(|(old, now)| now.as_ref() != Some(old))
    }

    /// The tables for a formula, which can stand in a cell of one of them.
    pub(super) fn tables_for(&self, place: Option<(u32, (u32, u32))>) -> Tables<'_> {
        let around = |table: &&Table| {
            let [top, left, bottom, right] = table.cells;
            place.is_some_and(|(sheet, (row, column))| {
                sheet == table.sheet
                    && (top..=bottom).contains(&row)
                    && (left..=right).contains(&column)
            })
        };
        Tables {
            all: &self.tables,
            own: self.tables.iter().find(around),
            in_file: self.in_file,
        }
    }

    pub(super) fn in_sheet(&self, sheet: u32) -> impl Iterator<Item = Shift> {
        let lines = self.lines.iter();
        lines.filter_map(move |(tab, shift)| (tab.number == sheet).then_some(*shift))
    }

    /// Where a line of a sheet is now.
    pub(super) fn line(&self, sheet: u32, rows: bool, line: u32) -> Option<u32> {
        let mut shifts = self.in_sheet(sheet).filter(|shift| shift.rows == rows);
        shifts.try_fold(line, |line, shift| shift.line(line))
    }

    fn ranges(&self, sheet: u32, ranges: &str) -> String {
        let shifts = self.in_sheet(sheet);
        shifts.fold(ranges.to_owned(), |ranges, shift| shift.ranges(&ranges))
    }

    fn formula(&self, sheet: u32, own: Option<&Table>, formula: &str) -> String {
        let mut formula = formula.to_owned();
        for (tab, shift) in &self.lines {
            formula = shift_formula(&formula, tab.number == sheet, &tab.name, *shift);
        }
        edit_sheets(&mut formula, &self.names);
        let tables = self.tables_for(None);
        edit_columns(&mut formula, Tables { own, ..tables });
        formula
    }
}

/// The tables of the workbook, with the names that their columns have now and the headings that they need.
pub(super) fn tables(moves: &Moves<'_>, model: &Model, package: &mut Edits<'_>) -> Found {
    let mut found = Found::default();
    for tab in moves.tabs {
        let Some(sheet) = model.sheets.iter().find(|sheet| sheet.number == tab.number) else {
            continue;
        };
        let relations = package.package.relations(&tab.part).into_values();
        for relation in relations.filter(|relation| relation.kind.ends_with("/table")) {
            let xml = package.text(&relation.target).unwrap_or_default();
            match Document::parse(&xml) {
                Ok(parsed) => {
                    table(parsed.root_element(), moves, model, sheet, &mut found);
                }
                Err(_) => found.has_others = true,
            }
        }
    }
    found
}

/// Goes through the parts of the package that say where cells are.
pub(super) fn follow(
    moves: &Moves<'_>,
    model: &Model,
    package: &mut Edits<'_>,
) -> Result<(), String> {
    let mut seen = HashSet::new();
    for tab in moves.tabs {
        let Some(sheet) = model.sheets.iter().find(|sheet| sheet.number == tab.number) else {
            continue;
        };
        let edited = moves.edited.contains(&tab.number);
        let mut gone = HashSet::new();
        let mut waiting = vec![tab.part.clone()];
        while let Some(from) = waiting.pop() {
            for (id, relation) in package.package.relations(&from) {
                let kind = relation.kind.rsplit('/').next().unwrap_or_default();
                let is_table = kind == "table";
                if relation.external
                    || !KINDS.contains(&kind)
                    || (moves.is_empty() && !(is_table && edited))
                    || !seen.insert(relation.target.clone())
                {
                    continue;
                }
                let Ok(mut xml) = package.text(&relation.target) else {
                    continue;
                };
                // Excel does not close the line breaks in the words of a control.
                if kind == "vmlDrawing" && !xml.contains("</br>") {
                    xml = xml.replace("<br>", "<br/>");
                }
                let Ok(parsed) = Document::parse(&xml) else {
                    continue;
                };
                let root = parsed.root_element();
                let edits = if is_table {
                    table(root, moves, model, sheet, &mut Found::default())
                } else {
                    Follower::new(moves, tab.number).through(root)
                };
                match edits {
                    Some(edits) if edits.is_empty() => {}
                    Some(edits) => package.put(&relation.target, spliced(&xml, edits)),
                    None => {
                        package.remove(&relation.target);
                        package.unrelate(&from, &id);
                        gone.insert(id);
                    }
                }
                waiting.push(relation.target);
            }
        }
        if !moves.is_empty() {
            let xml = package.text(&tab.part)?;
            let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
            let mut follower = Follower::new(moves, tab.number);
            follower.gone = gone;
            let edits = follower.through(parsed.root_element()).unwrap_or_default();
            if !edits.is_empty() {
                package.put(&tab.part, spliced(&xml, edits));
            }
        }
    }
    Ok(())
}

/// Follows what one part says of the cells of its sheet.
pub(super) struct Follower<'a> {
    moves: &'a Moves<'a>,
    sheet: u32,
    /// The tables of a sheet or the columns of a table that are no more, by their id.
    pub(super) gone: HashSet<String>,
    /// What the filter of a table covers. It goes with the headings.
    pub(super) filter: Option<String>,
    /// The table to which the part belongs.
    pub(super) table: Option<&'a Table>,
    edits: Vec<Edit>,
}

impl<'a> Follower<'a> {
    pub(super) fn new(moves: &'a Moves<'a>, sheet: u32) -> Self {
        Self {
            moves,
            sheet,
            gone: HashSet::new(),
            filter: None,
            table: None,
            edits: Vec::new(),
        }
    }

    /// The edits to a part. None if nothing of it is left.
    pub(super) fn through(mut self, root: Xml<'_, '_>) -> Option<Vec<Edit>> {
        self.follow(root).then_some(self.edits)
    }

    fn put(&mut self, range: Range<usize>, old: &str, new: &str) {
        if new != old {
            self.edits.push((range, escape(new)));
        }
    }

    /// Goes through an element and all that it holds. Says whether something of it is left.
    fn follow(&mut self, element: Xml<'_, '_>) -> bool {
        let name = element.tag_name().name();
        let id = match name {
            // The cells come from the model.
            "sheetData" => return true,
            "tablePart" => relation_id(element, "id"),
            "tableColumn" => element.attribute("id"),
            _ => None,
        };
        if id.is_some_and(|id| self.gone.contains(id)) {
            return false;
        }
        for attribute in element.attributes().filter(|it| it.namespace().is_none()) {
            let old = attribute.value();
            let new = match (name, attribute.name()) {
                ("autoFilter", "ref") if let Some(filter) = &self.filter => filter.clone(),
                ("location", "ref") => self.pivot_table(old),
                ("worksheetSource", "ref") => self.source(element, old),
                ("worksheetSource", "sheet") => match self.moves.names.get(&old.to_uppercase()) {
                    Some(Some(name)) => name.clone(),
                    _ => old.to_owned(),
                },
                ("filterColumn", "colId") => written(self.filtered_column(element, old)),
                ("brk", "id") => written(self.page_break(element, old)),
                place if RANGES.contains(&place) => self.moves.ranges(self.sheet, old),
                place if FORMULAS_IN.contains(&place) => {
                    self.moves.formula(self.sheet, self.table, old)
                }
                _ => continue,
            };
            if new.is_empty() && !old.is_empty() {
                return false;
            }
            self.put(attribute.range_value(), old, &new);
        }
        if let Some(text) = element.first_child().filter(Xml::is_text) {
            let old = text.text().unwrap_or_default();
            // In a chart it names the sheet as well.
            let is_formula = FORMULAS.contains(&name) || (name == "sqref" && old.contains('!'));
            if name == "sqref" && !is_formula {
                let new = self.moves.ranges(self.sheet, old);
                if new.is_empty() {
                    return false;
                }
                self.put(text.range(), old, &new);
            } else if is_formula {
                let new = self.moves.formula(self.sheet, self.table, old);
                self.put(text.range(), old, &new);
            }
        }
        if let Some(from) = child(element, "from") {
            self.anchor(element, from);
        }
        if name == "ClientData" && self.note(element).is_none() {
            return false;
        }
        self.follow_children(element, name)
    }

    fn follow_children(&mut self, element: Xml<'_, '_>, name: &str) -> bool {
        let mut left = 0;
        let mut gone = Vec::new();
        for child in element.children().filter(Xml::is_element) {
            let known = self.edits.len();
            if self.follow(child) {
                left += 1;
                continue;
            }
            if WITH_PARENT.contains(&child.tag_name().name()) {
                return false;
            }
            self.edits.truncate(known);
            gone.push((child.range(), String::new()));
        }
        if !gone.is_empty() && left == 0 && LISTS.contains(&name) {
            return false;
        }
        if !gone.is_empty() && name != "tableColumns" {
            for count in ["count", "manualBreakCount"] {
                if let Some(count) = element.attribute_node(count) {
                    self.put(count.range_value(), count.value(), &left.to_string());
                }
            }
        }
        self.edits.append(&mut gone);
        true
    }

    /// A pivot table keeps its size, because it says itself what stands in each of its lines.
    fn pivot_table(&self, cells: &str) -> String {
        let now = self.moves.ranges(self.sheet, cells);
        match (parse_range(cells), parse_range(&now)) {
            (Some([top, left, bottom, right]), Some([row, column, ..])) => {
                range_name([row, column, row + bottom - top, column + right - left])
            }
            _ => now,
        }
    }

    /// The cells from which a pivot table takes its values. They can be on another sheet.
    fn source(&self, source: Xml<'_, '_>, ranges: &str) -> String {
        let name = source.attribute("sheet").unwrap_or_default();
        let mut tabs = self.moves.tabs.iter();
        let tab = tabs.find(|tab| tab.name.eq_ignore_ascii_case(name));
        let moved = tab.map(|tab| self.moves.ranges(tab.number, ranges));
        moved
            .filter(|ranges| !ranges.is_empty())
            .unwrap_or_else(|| ranges.to_owned())
    }

    /// A filter counts its columns from its own first one.
    fn filtered_column(&self, column: Xml<'_, '_>, number: &str) -> Option<u32> {
        let left = |ranges: &str| parse_range(ranges).map(|[_, left, ..]| left);
        let ranges = column.parent_element()?.attribute("ref")?;
        let at = left(ranges)? + number.parse::<u32>().ok()?;
        let at = self.moves.line(self.sheet, false, at)?;
        at.checked_sub(left(&self.moves.ranges(self.sheet, ranges))?)
    }

    fn page_break(&self, element: Xml<'_, '_>, line: &str) -> Option<u32> {
        let list = element.parent_element()?;
        let rows = list.tag_name().name() == "rowBreaks";
        self.moves.line(self.sheet, rows, line.parse().ok()?)
    }

    /// A picture, a chart or a control goes with the cells under its first corner. It grows and shrinks
    /// with the ones under it, unless it says otherwise.
    fn anchor(&mut self, anchor: Xml<'_, '_>, from: Xml<'_, '_>) {
        let on = |name: &str| matches!(anchor.attribute(name), Some("1" | "true"));
        let (moves, stretches) = match (anchor.tag_name().name(), anchor.attribute("editAs")) {
            ("anchor", _) => (
                on("moveWithCells") || on("sizeWithCells"),
                on("sizeWithCells"),
            ),
            (_, Some("absolute")) => (false, false),
            (_, Some("oneCell")) => (true, false),
            _ => (true, true),
        };
        let shifts: Vec<Shift> = self.moves.in_sheet(self.sheet).collect();
        if !moves || shifts.is_empty() {
            return;
        }
        let to = child(anchor, "to");
        for (rows, line, offset) in [(true, "row", "rowOff"), (false, "col", "colOff")] {
            let number = |corner: Xml<'_, '_>, name: &str| -> Option<u32> {
                child(corner, name)?.text()?.trim().parse().ok()
            };
            let Some(first) = number(from, line) else {
                return;
            };
            let last = to.and_then(|to| number(to, line)).unwrap_or(first);
            let mut under = Under {
                first,
                last: last.max(first),
                starts_inside: true,
                ends_inside: to.and_then(|to| number(to, offset)) != Some(0),
            };
            for shift in shifts.iter().filter(|shift| shift.rows == rows) {
                under.shift(*shift, stretches);
            }
            let corners = [
                (Some(from), under.first, under.starts_inside),
                (to, under.last, under.ends_inside),
            ];
            for (corner, now, inside) in corners {
                let Some(corner) = corner else {
                    continue;
                };
                self.put_number(corner, line, now);
                if !inside {
                    self.put_number(corner, offset, 0);
                }
            }
        }
    }

    fn put_number(&mut self, element: Xml<'_, '_>, name: &str, number: u32) {
        let text = child(element, name).and_then(|child| child.first_child());
        if let Some(text) = text {
            let old = text.text().unwrap_or_default().trim().to_owned();
            self.put(text.range(), &old, &number.to_string());
        }
    }

    /// The box of a note goes where the cell of the note goes, and a control where its corner goes.
    /// None if the cell is gone.
    fn note(&mut self, data: Xml<'_, '_>) -> Option<()> {
        let anchor = child(data, "Anchor").and_then(|anchor| anchor.first_child());
        let mut corners: Vec<u32> =
            anchor
                .and_then(|anchor| anchor.text())
                .map_or_default(|text| {
                    let numbers = text.split(',').map(|number| number.trim().parse());
                    numbers.collect::<Result<_, _>>().unwrap_or_default()
                });
        for (name, rows, places) in [("Row", true, [2, 6]), ("Column", false, [0, 4])] {
            let cell = child(data, name).and_then(|cell| cell.text()?.trim().parse().ok());
            let Some(line) = cell.or_else(|| corners.get(places[0]).copied()) else {
                continue;
            };
            let now = match (self.moves.line(self.sheet, rows, line), cell) {
                (Some(now), _) => now,
                (None, Some(_)) => return None,
                (None, None) => line,
            };
            self.put_number(data, name, now);
            for place in places {
                if let Some(corner) = corners.get_mut(place) {
                    *corner = (*corner + now).saturating_sub(line);
                }
            }
        }
        if let Some(anchor) = anchor
            && !corners.is_empty()
        {
            let old = anchor.text().unwrap_or_default();
            let new: Vec<String> = corners.iter().map(u32::to_string).collect();
            let same = old.split(',').map(str::trim).eq(new.iter().map(|it| &**it));
            if !same {
                self.put(anchor.range(), old, &new.join(", "));
            }
        }
        Some(())
    }
}

/// The lines under the two corners of a picture. A corner lies inside of its line or on its edge.
struct Under {
    first: u32,
    last: u32,
    starts_inside: bool,
    ends_inside: bool,
}

impl Under {
    fn shift(&mut self, shift: Shift, stretches: bool) {
        let Self { first, last, .. } = *self;
        let on_edge = shift.count > 0 && shift.at == last && first < last && !self.ends_inside;
        let start = shift.line(first);
        let end = if on_edge {
            Some(last)
        } else {
            shift.line(last)
        };
        match (start, end) {
            (Some(start), Some(end)) if stretches => (self.first, self.last) = (start, end),
            (None, Some(end)) if stretches => {
                (self.first, self.last, self.starts_inside) = (shift.at, end, false);
            }
            (Some(start), None) if stretches => {
                (self.first, self.last, self.ends_inside) = (start, shift.at, false);
            }
            // It keeps its size, also when all lines under it are gone.
            _ => {
                self.first = start.unwrap_or(shift.at);
                self.last = self.first + (last - first);
            }
        }
    }
}

fn written(number: Option<u32>) -> String {
    number.map_or_default(|number| number.to_string())
}
