use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    time::{Duration, Instant},
};

use document::Unwritable;
use package::{
    Edit, Edits, RELATIONSHIPS, Relation, Xml, appended, attributes_but, child, children, escape,
    relation_id, spliced, tag_name, xml_of,
};
use roxmltree::Document;

use crate::{
    blank,
    calculate::{calculated, without_results},
    formats,
    formula::{cell_name, column_name, parse_cell, parse_range, range_name},
    model::{Cell, Frozen, Look, Model, Sheet, Value},
    read::{
        self, ANCHORS, STYLES_PART, WORKBOOK_PART, cell_of, column_styles_of, formula_of,
        frozen_of, hidden_columns_of, is_on, merges_of, part_of, widths_of,
    },
};

const SHEET_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const SHEET_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const STYLES_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";
const STYLES_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";
const SHEET_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const AFTER_MERGES: [&str; 22] = [
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "picture",
    "oleObjects",
    "controls",
    "tableParts",
    "extLst",
];

const AFTER_VIEWS: [&str; 3] = ["sheetFormatPr", "cols", "sheetData"];

const AFTER_CALCULATION: [&str; 9] = [
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

fn value_xml(cell: &Cell, formula: &str) -> (Option<&'static str>, String) {
    match cell.value.as_ref() {
        None => (None, formula.to_owned()),
        Some(Value::Number(number)) => (None, format!("{formula}<v>{number}</v>")),
        Some(Value::Bool(on)) => (Some("b"), format!("{formula}<v>{}</v>", u8::from(*on))),
        Some(Value::Error { error }) => (Some("e"), format!("{formula}<v>{}</v>", escape(error))),
        Some(Value::Text(text)) if cell.iso_date => {
            (Some("d"), format!("{formula}<v>{}</v>", escape(text)))
        }
        Some(Value::Text(text)) if formula.is_empty() => (
            Some("inlineStr"),
            format!(r#"<is><t xml:space="preserve">{}</t></is>"#, escape(text)),
        ),
        Some(Value::Text(text)) => (Some("str"), format!("{formula}<v>{}</v>", escape(text))),
    }
}

fn cell_xml(row: u32, column: u32, cell: &Cell) -> String {
    let formula = cell.formula.as_deref().map_or_else(String::new, |formula| {
        format!("<f>{}</f>", escape(formula.trim_start_matches('=')))
    });
    let (kind, inner) = value_xml(cell, &formula);
    let mut xml = format!(r#"<c r="{}""#, cell_name(row, column));
    if let Some(style) = cell.style {
        let _ = write!(xml, r#" s="{style}""#);
    }
    if let Some(kind) = kind {
        let _ = write!(xml, r#" t="{kind}""#);
    }
    if inner.is_empty() {
        xml.push_str("/>");
    } else {
        let _ = write!(xml, ">{inner}</c>");
    }
    xml
}

fn kept_formula_cell(element: Xml<'_, '_>, formula: Xml<'_, '_>, cell: &Cell) -> String {
    let (kind, inner) = value_xml(cell, xml_of(formula));
    let mut text = format!("<c{}", attributes_but(element, &["s", "t"]));
    if let Some(style) = cell.style {
        let _ = write!(text, r#" s="{style}""#);
    }
    if let Some(kind) = kind {
        let _ = write!(text, r#" t="{kind}""#);
    }
    let others: String = element
        .children()
        .filter(|part| part.is_element() && !matches!(part.tag_name().name(), "f" | "v" | "is"))
        .map(xml_of)
        .collect();
    let _ = write!(text, ">{inner}{others}</c>");
    text
}

#[derive(Default)]
struct Shared {
    groups: HashMap<String, (String, u32, u32)>,
    lost: HashSet<String>,
}

fn cell_edit(
    element: Xml<'_, '_>,
    (row, column): (u32, u32),
    model: Option<&Cell>,
    file: Cell,
    shared: &mut Shared,
) -> Option<String> {
    let formula = child(element, "f");
    let text = formula
        .and_then(|formula| formula_of(formula, row, column, &mut shared.groups))
        .filter(|text| !text.is_empty());
    let group = formula
        .filter(|formula| formula.attribute("t") == Some("shared"))
        .and_then(|formula| formula.attribute("si"));
    let holds_group = group.is_some() && formula.is_some_and(|formula| formula.text().is_some());
    let lost = !holds_group && group.is_some_and(|group| shared.lost.contains(group));
    match (model, formula) {
        (Some(cell), Some(formula))
            if !lost
                && cell
                    .formula
                    .as_deref()
                    .map(|text| text.trim_start_matches('='))
                    == text.as_deref() =>
        {
            (file.value != cell.value || file.style != cell.style)
                .then(|| kept_formula_cell(element, formula, cell))
        }
        (Some(cell), None) if cell.formula.is_none() => {
            (file != *cell).then(|| cell_xml(row, column, cell))
        }
        _ => {
            if holds_group && let Some(group) = group {
                shared.lost.insert(group.to_owned());
            }
            Some(model.map_or_else(String::new, |cell| cell_xml(row, column, cell)))
        }
    }
}

fn patch_sheet(xml: &str, sheet: &Sheet, strings: &[String]) -> Result<Option<String>, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let data = child(parsed.root_element(), "sheetData").ok_or("the sheet has no data")?;
    let mut waiting: BTreeMap<u32, BTreeMap<u32, &Cell>> = BTreeMap::new();
    for ((row, column), cell) in &sheet.cells {
        waiting.entry(*row).or_default().insert(*column, cell);
    }
    let mut edits: Vec<Edit> = Vec::new();
    let mut shared = Shared::default();
    for row_element in children(data, "row") {
        let Some(row) = row_element
            .attribute("r")
            .and_then(|row| row.parse::<u32>().ok())
            .and_then(|row| row.checked_sub(1))
        else {
            continue;
        };
        let mut wanted = waiting.remove(&row).unwrap_or_default();
        let mut last_end = None;
        for element in children(row_element, "c") {
            let Some((_, column)) = element.attribute("r").and_then(parse_cell) else {
                continue;
            };
            let before: Vec<u32> = wanted.range(..column).map(|(column, _)| *column).collect();
            let mut added = String::new();
            for earlier in before {
                if let Some(cell) = wanted.remove(&earlier) {
                    added.push_str(&cell_xml(row, earlier, cell));
                }
            }
            if !added.is_empty() {
                edits.push((element.range().start..element.range().start, added));
            }
            let model = wanted.remove(&column);
            let file = cell_of(element, strings).map_err(|error| error.0)?;
            if let Some(new) = cell_edit(element, (row, column), model, file, &mut shared) {
                edits.push((element.range(), new));
            }
            last_end = Some(element.range().end);
        }
        if !wanted.is_empty() {
            let added: String = wanted
                .iter()
                .map(|(column, cell)| cell_xml(row, *column, cell))
                .collect();
            edits.push(match last_end {
                Some(end) => (end..end, added),
                None => appended(row_element, added),
            });
        }
    }
    if !waiting.is_empty() {
        add_rows(data, sheet, &waiting, &mut edits);
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.extend(dimension_edit(parsed.root_element(), sheet));
    Ok(Some(spliced(xml, edits)))
}

fn dimension_edit(root: Xml<'_, '_>, sheet: &Sheet) -> Option<Edit> {
    let dimension = child(root, "dimension")?;
    let stated = dimension.attribute("ref")?;
    let [top, left, bottom, right] = parse_range(stated)?;
    let (rows, columns) = sheet.size();
    if rows <= bottom + 1 && columns <= right + 1 {
        return None;
    }
    let grown = format!(
        "{}:{}",
        cell_name(top, left),
        cell_name(rows.max(bottom + 1) - 1, columns.max(right + 1) - 1)
    );
    let text = xml_of(dimension).replacen(stated, &grown, 1);
    Some((dimension.range(), text))
}

fn add_rows(
    data: Xml<'_, '_>,
    sheet: &Sheet,
    waiting: &BTreeMap<u32, BTreeMap<u32, &Cell>>,
    edits: &mut Vec<Edit>,
) {
    let rows: Vec<(u32, Xml<'_, '_>)> = children(data, "row")
        .filter_map(|row| {
            let number = row.attribute("r")?.parse::<u32>().ok()?.checked_sub(1)?;
            Some((number, row))
        })
        .collect();
    let mut last = String::new();
    for (row, cells) in waiting {
        let mut text = format!("{}>", row_tag(sheet, *row));
        for (column, cell) in cells {
            text.push_str(&cell_xml(*row, *column, cell));
        }
        text.push_str("</row>");
        match rows.iter().find(|(number, _)| number > row) {
            Some((_, next)) => edits.push((next.range().start..next.range().start, text)),
            None => last.push_str(&text),
        }
    }
    if last.is_empty() {
        return;
    }
    edits.push(match rows.last() {
        Some((_, element)) => (element.range().end..element.range().end, last),
        None => appended(data, last),
    });
}

fn anchor_edits(root: Xml<'_, '_>, sheet: &Sheet) -> Vec<Edit> {
    let elements = root
        .descendants()
        .filter(Xml::is_element)
        .filter(|element| {
            ANCHORS.iter().any(|(tag, attribute)| {
                *tag == element.tag_name().name() && element.has_attribute(*attribute)
            })
        });
    elements
        .zip(&sheet.anchors)
        .filter_map(|(element, anchor)| {
            let old = element.attribute(anchor.attribute)?;
            if old == anchor.ranges {
                return None;
            }
            if anchor.ranges.is_empty() {
                return Some((element.range(), String::new()));
            }
            let new = xml_of(element).replacen(
                &format!(r#"{}="{old}""#, anchor.attribute),
                &format!(r#"{}="{}""#, anchor.attribute, anchor.ranges),
                1,
            );
            Some((element.range(), new))
        })
        .collect()
}

fn whole_sheet(xml: &str, sheet: &Sheet) -> Result<String, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let data = child(root, "sheetData").ok_or("the sheet has no data")?;
    let mut edits = anchor_edits(root, sheet);
    edits.push((
        data.range(),
        format!("<sheetData>{}</sheetData>", rows_xml(sheet)),
    ));
    if let Some(dimension) = child(root, "dimension") {
        let (rows, columns) = sheet.size();
        let name = format!(
            r#"<dimension ref="A1:{}{}"/>"#,
            column_name(columns.saturating_sub(1)),
            rows.max(1)
        );
        edits.push((dimension.range(), name));
    }
    Ok(spliced(xml, edits))
}

fn row_tag(sheet: &Sheet, row: u32) -> String {
    let mut tag = format!(r#"<row r="{}""#, row + 1);
    if let Some(look) = sheet.row_looks.get(&row) {
        let _ = write!(tag, " {look}");
    }
    if sheet.hidden_rows.contains(&row) {
        tag.push_str(r#" hidden="1""#);
    }
    if let Some(height) = sheet.heights.get(&row) {
        let _ = write!(tag, r#" ht="{height}" customHeight="1""#);
    }
    tag
}

fn rows_xml(sheet: &Sheet) -> String {
    let mut rows: BTreeMap<u32, String> = sheet
        .heights
        .keys()
        .chain(sheet.row_looks.keys())
        .chain(&sheet.hidden_rows)
        .map(|row| (*row, String::new()))
        .collect();
    for ((row, column), cell) in &sheet.cells {
        rows.entry(*row)
            .or_default()
            .push_str(&cell_xml(*row, *column, cell));
    }
    let mut text = String::new();
    for (row, cells) in rows {
        let tag = row_tag(sheet, row);
        if cells.is_empty() {
            let _ = write!(text, "{tag}/>");
        } else {
            let _ = write!(text, "{tag}>{cells}</row>");
        }
    }
    text
}

fn columns_edit(root: Xml<'_, '_>, data_start: usize, sheet: &Sheet) -> Option<Edit> {
    if widths_of(root) == sheet.widths
        && hidden_columns_of(root) == sheet.hidden_columns
        && column_styles_of(root) == sheet.column_styles
    {
        return None;
    }
    let lines: BTreeSet<u32> = sheet
        .widths
        .keys()
        .chain(sheet.column_looks.keys())
        .chain(sheet.column_styles.keys())
        .chain(&sheet.hidden_columns)
        .copied()
        .collect();
    let mut text = String::new();
    for line in lines {
        let number = line + 1;
        let _ = write!(text, r#"<col min="{number}" max="{number}""#);
        if let Some(width) = sheet.widths.get(&line) {
            let _ = write!(text, r#" width="{width}" customWidth="1""#);
        }
        if let Some(look) = sheet.column_looks.get(&line) {
            let _ = write!(text, " {look}");
        }
        if let Some(style) = sheet.column_styles.get(&line) {
            let _ = write!(text, r#" style="{style}""#);
        }
        if sheet.hidden_columns.contains(&line) {
            text.push_str(r#" hidden="1""#);
        }
        text.push_str("/>");
    }
    let columns = child(root, "cols");
    if text.is_empty() {
        return columns.map(|columns| (columns.range(), String::new()));
    }
    let text = format!("<cols>{text}</cols>");
    Some(columns.map_or_else(
        || (data_start..data_start, text.clone()),
        |columns| (columns.range(), text.clone()),
    ))
}

fn pane_xml(frozen: Frozen, prefix: &str) -> String {
    if !frozen.is_frozen() {
        return String::new();
    }
    let mut text = format!("<{prefix}pane");
    if frozen.columns > 0 {
        let _ = write!(text, r#" xSplit="{}""#, frozen.columns);
    }
    if frozen.rows > 0 {
        let _ = write!(text, r#" ySplit="{}""#, frozen.rows);
    }
    let active = match (frozen.rows > 0, frozen.columns > 0) {
        (true, true) => "bottomRight",
        (true, false) => "bottomLeft",
        _ => "topRight",
    };
    let _ = write!(
        text,
        r#" topLeftCell="{}" activePane="{active}" state="frozen"/>"#,
        cell_name(frozen.top + frozen.rows, frozen.left + frozen.columns)
    );
    text
}

fn sheet_view_xml(view: Xml<'_, '_>, frozen: Frozen) -> String {
    let name = tag_name(view);
    let prefix = name
        .rsplit_once(':')
        .map_or_else(String::new, |(prefix, _)| format!("{prefix}:"));
    let gone: &[&str] = if frozen.is_frozen() {
        &["topLeftCell"]
    } else {
        &[]
    };
    let mut text = format!("<{name}{}", attributes_but(view, gone));
    if frozen.is_frozen() && (frozen.top, frozen.left) != (0, 0) {
        let _ = write!(
            text,
            r#" topLeftCell="{}""#,
            cell_name(frozen.top, frozen.left)
        );
    }
    text.push('>');
    text.push_str(&pane_xml(frozen, &prefix));
    for part in view
        .children()
        .filter(|part| part.is_element() && !matches!(part.tag_name().name(), "pane" | "selection"))
    {
        text.push_str(xml_of(part));
    }
    let _ = write!(text, "</{name}>");
    text
}

fn panes_edit(root: Xml<'_, '_>, sheet: &Sheet) -> Option<Edit> {
    if frozen_of(root) == sheet.frozen {
        return None;
    }
    let views = child(root, "sheetViews");
    if let Some(view) = views.and_then(|views| child(views, "sheetView")) {
        return Some((view.range(), sheet_view_xml(view, sheet.frozen)));
    }
    let text = format!(
        r#"<sheetViews><sheetView workbookViewId="0">{}</sheetView></sheetViews>"#,
        pane_xml(sheet.frozen, "")
    );
    if let Some(views) = views {
        return Some((views.range(), text));
    }
    let at = root
        .children()
        .filter(Xml::is_element)
        .find(|element| AFTER_VIEWS.contains(&element.tag_name().name()))?
        .range()
        .start;
    Some((at..at, text))
}

fn merges_edit(root: Xml<'_, '_>, sheet: &Sheet) -> Option<Edit> {
    if merges_of(root) == sheet.merges {
        return None;
    }
    let mut cells = String::new();
    for merge in &sheet.merges {
        let _ = write!(cells, r#"<mergeCell ref="{}"/>"#, range_name(*merge));
    }
    let text = if cells.is_empty() {
        String::new()
    } else {
        format!(
            r#"<mergeCells count="{}">{cells}</mergeCells>"#,
            sheet.merges.len()
        )
    };
    if let Some(merges) = child(root, "mergeCells") {
        return Some((merges.range(), text));
    }
    let at = root
        .children()
        .filter(Xml::is_element)
        .find(|element| AFTER_MERGES.contains(&element.tag_name().name()))
        .map_or_else(
            || appended(root, String::new()).0.start,
            |element| element.range().start,
        );
    Some((at..at, text))
}

fn row_edit(row: Xml<'_, '_>, sheet: &Sheet, line: u32) -> Option<Edit> {
    let wanted = sheet.heights.get(&line).copied();
    let stated = row.attribute("ht").and_then(|height| height.parse().ok());
    let hidden = sheet.hidden_rows.contains(&line);
    if wanted == stated && hidden == is_on(row.attribute("hidden")) {
        return None;
    }
    let start = row.range().start;
    let end = xml_of(row).find('>')?;
    let closed = xml_of(row)[..end].ends_with('/');
    let kept = attributes_but(row, &["ht", "customHeight", "hidden"]);
    let mut tag = format!("<{}{kept}", tag_name(row));
    if hidden {
        tag.push_str(r#" hidden="1""#);
    }
    if let Some(height) = wanted {
        let _ = write!(tag, r#" ht="{height}" customHeight="1""#);
    }
    Some((start..start + end - usize::from(closed), tag))
}

fn layout_edits(xml: &str, sheet: &Sheet) -> Result<Vec<Edit>, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let data = child(root, "sheetData").ok_or("the sheet has no data")?;
    let mut edits: Vec<Edit> = Vec::new();
    edits.extend(panes_edit(root, sheet));
    edits.extend(columns_edit(root, data.range().start, sheet));
    edits.extend(merges_edit(root, sheet));
    let mut known = BTreeSet::new();
    for row in children(data, "row") {
        let Some(line) = row
            .attribute("r")
            .and_then(|row| row.parse::<u32>().ok())
            .and_then(|row| row.checked_sub(1))
        else {
            continue;
        };
        known.insert(line);
        edits.extend(row_edit(row, sheet, line));
    }
    let missing: BTreeMap<u32, BTreeMap<u32, &Cell>> = sheet
        .heights
        .keys()
        .chain(&sheet.hidden_rows)
        .filter(|line| !known.contains(line))
        .map(|line| (*line, BTreeMap::new()))
        .collect();
    if !missing.is_empty() {
        add_rows(data, sheet, &missing, &mut edits);
    }
    Ok(edits)
}

fn write_sheet(xml: &str, sheet: &Sheet, strings: &[String]) -> Result<Option<String>, String> {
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

/// The entry of a tab with this name, and otherwise as the file spells it.
fn named_entry(entry: Xml<'_, '_>, name: &str) -> String {
    let xml = xml_of(entry);
    let stated = entry.attribute_node("name");
    let Some(stated) = stated.filter(|stated| stated.value() != name) else {
        return xml.to_owned();
    };
    let start = entry.range().start;
    let value = stated.range_value();
    format!(
        "{}{}{}",
        &xml[..value.start - start],
        escape(name).replace('\'', "&apos;"),
        &xml[value.end - start..]
    )
}

fn add_sheet(sheet: &Sheet, prefix: &str, package: &mut Edits<'_>) -> Result<String, String> {
    let number = sheet.number;
    let part = format!("xl/worksheets/sheetN{number}.xml");
    let id = format!("rIdSheet{number}");
    package.add(&part, new_sheet_xml(sheet)?, SHEET_TYPE);
    let relation = Relation {
        kind: SHEET_KIND.to_owned(),
        target: part,
        external: false,
    };
    package.relate(WORKBOOK_PART, &id, relation);
    Ok(format!(
        r#"<{prefix}sheet xmlns:r="{RELATIONSHIPS}" name="{}" sheetId="{number}" r:id="{id}"/>"#,
        escape(&sheet.name)
    ))
}

fn workbook_edits(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let xml = package.text(WORKBOOK_PART)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let known: Vec<(u32, Xml<'_, '_>)> = children(list, "sheet")
        .filter_map(|entry| Some((entry.attribute("sheetId")?.parse().ok()?, entry)))
        .collect();
    let mut edits = name_edits(
        model,
        parsed.root_element(),
        known.iter().map(|(number, _)| *number),
    );
    let stated = known
        .iter()
        .map(|(number, entry)| (*number, entry.attribute("name").unwrap_or_default()));
    let wanted = model
        .sheets
        .iter()
        .map(|sheet| (sheet.number, sheet.name.as_str()));
    if !stated.eq(wanted) {
        let relations = package.package.relations(WORKBOOK_PART);
        for (number, entry) in &known {
            if model.sheets.iter().all(|sheet| sheet.number != *number)
                && let Some(id) = relation_id(*entry, "id")
            {
                package.unrelate(WORKBOOK_PART, id);
                if let Some(relation) = relations.get(id) {
                    package.remove(&relation.target);
                }
            }
        }
        let prefix = tag_name(list).trim_end_matches("sheets");
        let mut entries = String::new();
        for sheet in &model.sheets {
            let entry = known.iter().find(|(number, _)| *number == sheet.number);
            entries.push_str(&match entry {
                Some((_, entry)) => named_entry(*entry, &sheet.name),
                None => add_sheet(sheet, prefix, package)?,
            });
        }
        edits.push(match (known.first(), known.last()) {
            (Some((_, first)), Some((_, last))) => (first.range().start..last.range().end, entries),
            _ => appended(list, entries),
        });
    }
    if !edits.is_empty() {
        package.put(WORKBOOK_PART, spliced(&xml, edits));
    }
    Ok(())
}

fn name_edits(model: &Model, root: Xml<'_, '_>, original: impl Iterator<Item = u32>) -> Vec<Edit> {
    let Some(names) = child(root, "definedNames") else {
        return Vec::new();
    };
    let original: Vec<_> = original.collect();
    let positions: HashMap<_, _> = model
        .sheets
        .iter()
        .enumerate()
        .map(|(index, sheet)| (sheet.number, index))
        .collect();
    let definitions: HashMap<_, _> = model
        .names
        .iter()
        .map(|name| ((name.sheet_number, name.name.as_str()), &name.text))
        .collect();
    let mut edits = Vec::new();
    for name in children(names, "definedName") {
        let scope = if let Some(attr) = name.attribute_node("localSheetId") {
            let Some(&number) = attr
                .value()
                .parse::<usize>()
                .ok()
                .and_then(|i| original.get(i))
            else {
                continue;
            };
            let Some(index) = positions.get(&number) else {
                edits.push((name.range(), String::new()));
                continue;
            };
            if attr.value() != index.to_string() {
                edits.push((attr.range_value(), index.to_string()));
            }
            Some(number)
        } else {
            None
        };
        let key = (scope, name.attribute("name").unwrap_or_default());
        if let Some(&text) = definitions.get(&key)
            && name.text().unwrap_or_default() != text
            && let Some(node) = name.first_child().filter(Xml::is_text)
        {
            edits.push((node.range(), escape(text)));
        }
    }
    edits
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Recalculation {
    Asked,
    NotAsked,
    AsTheFileHasIt,
}

fn recalculation_edit(package: &mut Edits<'_>, recalculation: Recalculation) -> Result<(), String> {
    let asked = match recalculation {
        Recalculation::Asked => true,
        Recalculation::NotAsked => false,
        Recalculation::AsTheFileHasIt => return Ok(()),
    };
    let xml = package.text(WORKBOOK_PART)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let properties = child(root, "calcPr");
    let request = properties.and_then(|properties| {
        properties.attributes().find(|attribute| {
            attribute.namespace().is_none() && attribute.name() == "fullCalcOnLoad"
        })
    });
    if request.is_some_and(|request| matches!(request.value(), "1" | "true")) == asked {
        return Ok(());
    }
    let edit = match (properties, request) {
        (Some(_), Some(request)) if asked => (request.range_value(), "1".to_owned()),
        (Some(properties), Some(_)) if properties.attributes().len() == 1 => {
            (properties.range(), String::new())
        }
        (Some(_), Some(request)) => {
            let start = xml[..request.range().start].trim_end().len();
            (start..request.range().end, String::new())
        }
        (Some(properties), None) => {
            let at = properties.range().start + 1 + tag_name(properties).len();
            (at..at, r#" fullCalcOnLoad="1""#.to_owned())
        }
        (None, _) => {
            let at = root
                .children()
                .filter(Xml::is_element)
                .find(|element| AFTER_CALCULATION.contains(&element.tag_name().name()))
                .map_or_else(
                    || appended(root, String::new()).0.start,
                    |element| element.range().start,
                );
            (at..at, r#"<calcPr fullCalcOnLoad="1"/>"#.to_owned())
        }
    };
    package.put(WORKBOOK_PART, spliced(&xml, vec![edit]));
    Ok(())
}

fn font_xml(look: &Look, (font, size): (&str, f64)) -> String {
    let mut xml = String::from("<font>");
    if look.bold {
        xml.push_str("<b/>");
    }
    if look.italic {
        xml.push_str("<i/>");
    }
    if look.strike {
        xml.push_str("<strike/>");
    }
    if look.underline {
        xml.push_str("<u/>");
    }
    let _ = write!(xml, r#"<sz val="{}"/>"#, look.size.unwrap_or(size));
    if let Some(color) = &look.color {
        let _ = write!(xml, r#"<color rgb="FF{}"/>"#, escape(color));
    }
    let _ = write!(
        xml,
        r#"<name val="{}"/></font>"#,
        escape(look.font.as_deref().unwrap_or(font))
    );
    xml
}

struct NumberFormats {
    codes: Vec<(u32, String)>,
    next: u32,
    added: String,
}

impl NumberFormats {
    fn of(root: Xml<'_, '_>) -> Self {
        let codes: Vec<(u32, String)> = child(root, "numFmts").map_or_else(Vec::new, |list| {
            children(list, "numFmt")
                .filter_map(|format| {
                    let id = format.attribute("numFmtId")?.parse().ok()?;
                    Some((id, format.attribute("formatCode")?.to_owned()))
                })
                .collect()
        });
        let next = codes
            .iter()
            .map(|(id, _)| id + 1)
            .max()
            .unwrap_or(formats::FIRST_OWN)
            .max(formats::FIRST_OWN);
        Self {
            codes,
            next,
            added: String::new(),
        }
    }

    fn id(&mut self, code: &str) -> u32 {
        if let Some(id) = formats::built_in_id(code) {
            return id;
        }
        if let Some((id, _)) = self.codes.iter().find(|(_, known)| known == code) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        let _ = write!(
            self.added,
            r#"<numFmt numFmtId="{id}" formatCode="{}"/>"#,
            escape(code)
        );
        self.codes.push((id, code.to_owned()));
        id
    }
}

fn cell_format_xml(look: &Look, font: usize, fill: usize, format: u32) -> String {
    let mut xml = format!(
        r#"<xf numFmtId="{format}" fontId="{font}" fillId="{fill}" borderId="0" xfId="0" applyFont="1""#
    );
    if look.align.is_none() && look.vertical.is_none() && !look.wrap {
        xml.push_str("/>");
        return xml;
    }
    xml.push_str(r#" applyAlignment="1"><alignment"#);
    if let Some(align) = &look.align {
        let _ = write!(xml, r#" horizontal="{}""#, escape(align));
    }
    if let Some(vertical) = &look.vertical {
        let _ = write!(xml, r#" vertical="{}""#, escape(vertical));
    }
    if look.wrap {
        xml.push_str(r#" wrapText="1""#);
    }
    xml.push_str("/></xf>");
    xml
}

/// The list with more in it. How many it holds may stay unsaid, so the count goes.
fn grown(list: Xml<'_, '_>, added: &str) -> Edit {
    let name = tag_name(list);
    let held: String = list.children().map(xml_of).collect();
    let attributes = attributes_but(list, &["count"]);
    let text = format!("<{name}{attributes}>{held}{added}</{name}>");
    (list.range(), text)
}

fn add_looks(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let own = package.package.text(STYLES_PART);
    let xml = own.as_deref().unwrap_or(blank::STYLES);
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let count =
        |name: &str, item: &str| child(root, name).map_or(0, |list| children(list, item).count());
    let new_looks = &model.looks[count("cellXfs", "xf").min(model.looks.len())..];
    if new_looks.is_empty() {
        return Ok(());
    }
    let mut fonts = count("fonts", "font");
    let mut fills = count("fills", "fill");
    let mut formats = NumberFormats::of(root);
    let mut fonts_added = String::new();
    let mut fills_added = String::new();
    let mut cells_added = String::new();
    let default_font = model.default_font();
    for look in new_looks {
        fonts_added.push_str(&font_xml(look, default_font));
        fonts += 1;
        let fill = look.fill.as_ref().map_or(0, |fill| {
            let _ = write!(
                fills_added,
                r#"<fill><patternFill patternType="solid"><fgColor rgb="FF{}"/></patternFill></fill>"#,
                escape(fill)
            );
            fills += 1;
            fills - 1
        });
        let format = look
            .number_format
            .as_ref()
            .map_or(0, |code| formats.id(code));
        cells_added.push_str(&cell_format_xml(look, fonts - 1, fill, format));
    }
    let mut edits = Vec::new();
    for (name, added) in [
        ("numFmts", formats.added),
        ("fonts", fonts_added),
        ("fills", fills_added),
        ("cellXfs", cells_added),
    ] {
        match child(root, name) {
            _ if added.is_empty() => {}
            Some(list) => edits.push(grown(list, &added)),
            None if name == "numFmts" => {
                let first = root.first_element_child().ok_or("the styles are empty")?;
                let at = first.range().start;
                edits.push((at..at, format!("<numFmts>{added}</numFmts>")));
            }
            None => return Err(format!("the styles have no {name}")),
        }
    }
    let styles = spliced(xml, edits);
    if own.is_some() {
        package.put(STYLES_PART, styles);
        return Ok(());
    }
    // A workbook may come without styles. The first look that someone gives a cell needs them.
    let relations = package.package.relations(WORKBOOK_PART);
    if relations
        .values()
        .any(|relation| relation.kind.ends_with("/styles"))
    {
        return Err("the file keeps its styles somewhere else".to_owned());
    }
    let relation = Relation {
        kind: STYLES_KIND.to_owned(),
        target: STYLES_PART.to_owned(),
        external: false,
    };
    package.relate(WORKBOOK_PART, "rIdStyles", relation);
    package.add(STYLES_PART, styles, STYLES_TYPE);
    Ok(())
}

/// The part of each sheet by its number. Another program can name the parts anew when it saves.
fn sheet_parts(package: &mut Edits<'_>) -> Result<HashMap<u32, String>, String> {
    let xml = package.text(WORKBOOK_PART)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let relations = package.package.relations(WORKBOOK_PART);
    children(list, "sheet")
        .filter_map(|sheet| {
            let number = sheet.attribute("sheetId")?.parse().ok()?;
            let part = part_of(sheet, &relations).map_err(|error| error.0);
            Some(part.map(|part| (number, part.to_owned())))
        })
        .collect()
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
        let xml = package.text(part)?;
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
