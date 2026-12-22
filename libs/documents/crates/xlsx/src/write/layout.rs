use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
};

use package::{Edit, Xml, attributes_but, child, children, tag_name, xml_of};
use roxmltree::Document;

use super::{cells::add_rows, place_before};
use crate::{
    formula::{cell_name, range_name},
    model::{Cell, Frozen, Sheet},
    read::{column_styles_of, frozen_of, hidden_columns_of, is_on, merges_of, widths_of},
};

// What the schema of a sheet and of a workbook puts after the element that goes in.
const AFTER_MERGES: &str = "\
    phoneticPr conditionalFormatting dataValidations hyperlinks printOptions pageMargins \
    pageSetup headerFooter rowBreaks colBreaks customProperties cellWatches ignoredErrors \
    smartTags drawing legacyDrawing legacyDrawingHF picture oleObjects controls tableParts \
    extLst";

const AFTER_VIEWS: &str = "sheetFormatPr cols sheetData";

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
    let at = place_before(root, AFTER_VIEWS);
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
    let at = place_before(root, AFTER_MERGES);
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

pub(super) fn layout_edits(xml: &str, sheet: &Sheet) -> Result<Vec<Edit>, String> {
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
