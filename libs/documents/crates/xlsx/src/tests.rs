use document::{Assets, Format as _};
use package::{PACKAGE_RELATIONSHIPS, RELATIONSHIPS};
use roxmltree::Document;
use serde_json::{Value as Json, json};

use self::{
    office::{changed_parts, part, with},
    testing::Open,
};
use crate::{
    Cell, Model, Value, Xlsx,
    calculate::{CALCULATION_TIME, calculated},
    formula::parse_cell,
};

mod cells;
mod follow;
mod merge;
#[path = "../../package/testing.rs"]
mod office;
mod results;
mod tabs;
#[path = "../../document/testing.rs"]
mod testing;

const SHEET: &str = "xl/worksheets/sheet1.xml";
const WORKBOOK: &str = "xl/workbook.xml";
const LINKS: &str = "xl/_rels/workbook.xml.rels";
const STYLES: &str = "xl/styles.xml";
const TYPES: &str = "[Content_Types].xml";

/// Cells as Excel writes them, with things that the editor does not know. B5 and D5 wait for each other.
const CELLS: &str = concat!(
    r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:x14ac="http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac">"#,
    r#"<dimension ref="A1:D5"/><sheetData><row r="1" spans="1:2" x14ac:dyDescent="0.25"><c r="A1" s="1"><v>2</v></c><c r="B1" t="s"><v>0</v></c></row>"#,
    r#"<row r="2" ht="33" s="1" customFormat="1"><c r="A2"><v>3</v></c></row>"#,
    r#"<row r="3"><c r="A3"><f>A1+A2</f><v>5</v></c><c r="B3"><f t="shared" ref="B3:B4" si="0">A3*2</f><v>10</v></c></row>"#,
    r#"<row r="4"><c r="B4"><f t="shared" si="0"/><v>0</v></c></row>"#,
    r#"<row r="5"><c r="A5" t="d"><v>2026-10-12T10:11:12.123</v></c><c r="B5"><f>D5</f><v>7</v></c><c r="D5"><f>B5</f><v>7</v></c></row></sheetData>"#,
    r#"<mergeCells count="1"><mergeCell ref="A9:B11"/></mergeCells>"#,
    r#"<conditionalFormatting sqref="A2:A3 B4"><cfRule type="cellIs" priority="1" operator="greaterThan"><formula>1</formula></cfRule></conditionalFormatting>"#,
    r#"<hyperlinks><hyperlink ref="A2" r:id="rId1"/></hyperlinks><extLst><ext uri="{unknown}"/></extLst></worksheet>"#,
);
const LOOKS: &str = concat!(
    r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><fonts count="2"><font><sz val="13.5"/><name val="Cambria"/><scheme val="minor"/></font>"#,
    r#"<font><b/><sz val="12"/><color rgb="FFFF0000"/><name val="Arial"/></font></fonts><fills count="1"><fill><patternFill patternType="none"/></fill></fills>"#,
    r#"<borders count="1"><border/></borders><cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="0" fontId="1" fillId="0" borderId="0" quotePrefix="1"/></cellXfs>"#,
    r#"<dxfs count="1"><dxf><font><b/></font></dxf></dxfs></styleSheet>"#,
);

fn relationship(id: &str, kind: &str, target: &str) -> String {
    format!(r#"<Relationship Id="{id}" Type="{RELATIONSHIPS}/{kind}" Target="{target}"/>"#)
}

fn with_relationship(links: &str, id: &str, kind: &str, target: &str) -> String {
    let added = relationship(id, kind, target) + "</Relationships>";
    links.replace("</Relationships>", &added)
}

/// The sheet Data with the cells, a sheet that is a chart, and a name.
fn book() -> Vec<u8> {
    let new = crate::new_file(None).unwrap();
    let workbook = part(&new, WORKBOOK).replace("Sheet1", "Data").replace(
        "</sheets>",
        r#"<sheet name="Chart" sheetId="2" r:id="rId3"/></sheets><definedNames><definedName name="Top">Data!$A$2:$A$3</definedName></definedNames><calcPr calcId="191029"/>"#,
    );
    let links = part(&new, LINKS);
    let links = with_relationship(&links, "rId3", "chartsheet", "chartsheets/sheet1.xml");
    let links = with_relationship(&links, "rId4", "sharedStrings", "sharedStrings.xml");
    let link = format!(
        r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}"><Relationship Id="rId1" Type="{RELATIONSHIPS}/hyperlink" Target="https://example.com/" TargetMode="External"/></Relationships>"#
    );
    let parts = [
        (WORKBOOK, &*workbook),
        (LINKS, &links),
        (SHEET, CELLS),
        (STYLES, LOOKS),
        ("xl/worksheets/_rels/sheet1.xml.rels", &link),
        ("xl/sharedStrings.xml", "<sst><si><t>hello</t></si></sst>"),
        ("xl/chartsheets/sheet1.xml", "<chartsheet/>"),
    ];
    with(&new, &parts)
}

/// Sheets as Excel saves them, each with a number in A1. It numbers the parts anew in the order of the
/// tabs, and only `sheetId` stays with its sheet.
fn tabs(tabs: &[(u32, &str, f64)]) -> Vec<u8> {
    let new = crate::new_file(None).unwrap();
    let (mut sheets, mut links, mut parts) = (String::new(), String::new(), Vec::new());
    for (place, (number, name, value)) in (1..).zip(tabs) {
        let target = format!("worksheets/sheet{place}.xml");
        sheets += &format!(r#"<sheet name="{name}" sheetId="{number}" r:id="tab{place}"/>"#);
        links += &relationship(&format!("tab{place}"), "worksheet", &target);
        let cells = format!(
            r#"<worksheet><sheetData><row r="1"><c r="A1"><v>{value}</v></c></row></sheetData></worksheet>"#
        );
        parts.push((format!("xl/{target}"), cells));
    }
    let only = r#"<sheet name="Sheet1" sheetId="1" r:id="rId1"/>"#;
    let workbook = part(&new, WORKBOOK).replace(only, &sheets);
    parts.push((WORKBOOK.to_owned(), workbook));
    let only = relationship("rId1", "worksheet", "worksheets/sheet1.xml");
    parts.push((LINKS.to_owned(), part(&new, LINKS).replace(&only, &links)));
    let parts = parts.iter().map(|(name, text)| (&**name, &**text));
    with(&new, &parts.collect::<Vec<_>>())
}

fn read(file: &[u8]) -> Model {
    Xlsx::read(file, &mut Assets::default()).unwrap()
}

fn cell(model: &Model, sheet: &str, name: &str) -> Cell {
    let cells = &model.named(sheet).unwrap().cells;
    let cell = cells.get(&parse_cell(name).unwrap());
    cell.cloned().unwrap_or_default()
}

fn number(model: &Model, sheet: &str, name: &str) -> Option<f64> {
    match cell(model, sheet, name).value {
        Some(Value::Number(number)) => Some(number),
        _ => None,
    }
}

fn formula(model: &Model, sheet: &str, name: &str) -> String {
    cell(model, sheet, name).formula.unwrap_or_default()
}

fn names(model: &Model) -> Vec<&str> {
    model.sheets.iter().map(|sheet| &*sheet.name).collect()
}

fn ops(ops: Json) -> Json {
    json!({ "kind": "ops", "ops": ops })
}

fn set(cell: &str, value: impl Into<Json>) -> Json {
    json!({ "op": "setCell", "sheet": "Data", "cell": cell, "value": value.into() })
}

fn calculate(cell: &str, formula: &str) -> Json {
    json!({ "op": "setCell", "sheet": "Data", "cell": cell, "formula": formula })
}

fn look(range: &str, look: Json) -> Json {
    json!({ "op": "formatRange", "sheet": "Data", "range": range, "look": look })
}

fn lines(op: &str, at: u32, count: u32) -> Json {
    json!({ "op": op, "sheet": "Data", "at": at, "count": count })
}

/// A change as the editor sends it, for a sheet that it knows by its id.
fn change(kind: &str, sheet: &str, mut fields: Json) -> Json {
    fields["kind"] = json!(kind);
    fields["sheet"] = json!(sheet);
    fields
}

fn put(sheet: &str, row: u32, column: u32, value: impl Into<Json>) -> Json {
    let cell = json!({ "row": row, "column": column, "value": value.into() });
    change("cells", sheet, json!({ "cells": [cell] }))
}

fn assert_same(one: &Model, other: &Model) {
    let apart = Xlsx::compare(one, other);
    assert!(apart.is_empty(), "{apart:?}");
}

/// Saves over a file. What is saved has to hold what is open, in the order that Excel asks for.
fn save(open: &mut Open<Xlsx>, disk: &[u8]) -> Vec<u8> {
    let file = open.save(disk);
    changed_parts(disk, &file);
    let mut saved = read(&file);
    Xlsx::match_ids(&mut saved, &Xlsx::file_ids(open.model()));
    let calculation = calculated(open.model(), CALCULATION_TIME).unwrap();
    let mut current = calculation.model.into_owned();
    // A look that names no font has the one of the workbook.
    let (font, size) = current.default_font();
    let (font, size) = (font.to_owned(), size);
    for look in &mut current.looks {
        look.font.get_or_insert_with(|| font.clone());
        look.size.get_or_insert(size);
    }
    assert_same(&current, &saved);
    let order = [
        "dimension",
        "sheetViews",
        "cols",
        "sheetData",
        "mergeCells",
        "conditionalFormatting",
        "hyperlinks",
        "extLst",
    ];
    let xml = part(&file, SHEET);
    let sheet = Document::parse(&xml).unwrap();
    let place = |name: &str| order.iter().position(|known| *known == name).unwrap();
    let children = sheet.root_element().children();
    let places = children.map(|child| place(child.tag_name().name()));
    assert!(places.is_sorted(), "{xml}");
    file
}
