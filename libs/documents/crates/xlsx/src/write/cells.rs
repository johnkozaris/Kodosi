use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt::Write as _,
};

use package::{
    Edit, Xml, appended, attributes_but, child, children, escape, spliced, tag_name, xml_of,
};
use roxmltree::Document;

use crate::{
    formula::{cell_name, column_name, parse_cell, parse_range},
    model::{Cell, Sheet, Value},
    read::{ANCHORS, Words, cell_of, formula_of},
};

fn value_xml(cell: &Cell, formula: &str) -> (Option<&'static str>, String) {
    match cell.value.as_ref() {
        None => (None, formula.to_owned()),
        Some(Value::Number(number)) => (None, format!("{formula}<v>{number}</v>")),
        Some(Value::Bool(on)) => (Some("b"), format!("{formula}<v>{}</v>", u8::from(*on))),
        Some(Value::Error { error }) => (Some("e"), format!("{formula}<v>{}</v>", escape(error))),
        Some(Value::Text(text)) if cell.iso_date => {
            (Some("d"), format!("{formula}<v>{}</v>", escape(text)))
        }
        Some(Value::Text(text)) if formula.is_empty() => {
            let words = cell.kept.as_ref().and_then(|kept| kept.words.clone());
            let words =
                words.unwrap_or_else(|| format!(r#"<t xml:space="preserve">{}</t>"#, escape(text)));
            (Some("inlineStr"), format!("<is>{words}</is>"))
        }
        Some(Value::Text(text)) => (Some("str"), format!("{formula}<v>{}</v>", escape(text))),
    }
}

fn cell_xml(row: u32, column: u32, cell: &Cell) -> String {
    let kept = cell.kept.as_deref();
    let formula = cell.formula.as_deref().map_or_else(String::new, |formula| {
        let text = escape(formula.trim_start_matches('='));
        match kept.and_then(|kept| kept.array.as_ref()) {
            Some((attributes, rows, columns)) => {
                let first = cell_name(row, column);
                let last = cell_name(row + rows, column + columns);
                format!(r#"<f{attributes} ref="{first}:{last}">{text}</f>"#)
            }
            None => format!("<f>{text}</f>"),
        }
    });
    let (kind, inner) = value_xml(cell, &formula);
    let mut xml = format!(r#"<c r="{}""#, cell_name(row, column));
    xml.push_str(kept.map_or("", |kept| &kept.attributes));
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

/// The cell with another look, and everything else as it stands.
fn restyled(element: Xml<'_, '_>, style: Option<u32>) -> String {
    let name = tag_name(element);
    let kept = attributes_but(element, &["s"]);
    let style = style.map_or_else(String::new, |style| format!(r#" s="{style}""#));
    let start = 1 + name.len() + attributes_but(element, &[]).len();
    format!("<{name}{kept}{style}{}", &xml_of(element)[start..])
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
            if file == *cell {
                None
            } else if (&file.value, file.iso_date) == (&cell.value, cell.iso_date) {
                Some(restyled(element, cell.style))
            } else {
                Some(cell_xml(row, column, cell))
            }
        }
        _ => {
            if holds_group && let Some(group) = group {
                shared.lost.insert(group.to_owned());
            }
            Some(model.map_or_else(String::new, |cell| cell_xml(row, column, cell)))
        }
    }
}

pub(super) fn patch_sheet(
    xml: &str,
    sheet: &Sheet,
    strings: &[Words],
) -> Result<Option<String>, String> {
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

pub(super) fn add_rows(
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

pub(super) fn whole_sheet(xml: &str, sheet: &Sheet) -> Result<String, String> {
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
