use std::time::Duration;

use document::{Assets, Format as _, RefusedReason};
use package::{Edits, PACKAGE_RELATIONSHIPS, RELATIONSHIPS};
use roxmltree::Document;
use serde_json::{Value as Json, json};

use self::{
    office::{changed_parts, part, with},
    testing::Open,
};
use crate::{
    Cell, Model, Query, Value, Xlsx,
    calculate::{CALCULATION_TIME, calculated},
    formula::parse_cell,
};

#[path = "../../package/testing.rs"]
mod office;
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

#[test]
fn an_edit_changes_its_cell_and_the_results_that_follow_it_and_nothing_else() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    let unedited = Xlsx::write(open.model(), &file, &Assets::default()).unwrap();
    assert_eq!(unedited, file);
    open.edit(ops(json!([set("A2", 10)])));
    let new = save(&mut open, &file);
    assert_eq!(changed_parts(&file, &new), [SHEET]);
    let expected = CELLS
        .replace("<v>3</v>", "<v>10</v>")
        .replace("A1+A2</f><v>5</v>", "A1+A2</f><v>12</v>")
        .replace("A3*2</f><v>10</v>", "A3*2</f><v>24</v>");
    assert_eq!(part(&new, SHEET), expected);
}

#[test]
fn every_kind_of_edit_reaches_the_file() {
    let mut file = book();
    let mut open = Open::<Xlsx>::new(&file);
    let weight = json!({
        "italic": true, "fill": "00FF00", "numberFormat": "0.0\" kg\"", "align": "right",
        "wrap": true,
    });
    let on_sheet = json!([
        { "kind": "cells", "cells": [
            { "row": 0, "column": 0, "value": null },
            { "row": 2, "column": 0, "value": "a <b> & c", "formula": null },
            { "row": 4, "column": 0, "value": "no date" },
            { "row": 6, "column": 2, "value": true, "look": { "underline": true } },
        ] },
        { "kind": "format", "range": [6, 0, 7, 1], "look": weight },
        { "kind": "clear", "range": [0, 0, 6, 1] },
        { "kind": "columnStyle", "column": 3, "look": { "bold": true } },
        { "kind": "columnStyle", "column": 3, "look": null },
        { "kind": "size", "widths": { "0": 25 }, "heights": { "0": 40, "11": 12 } },
        { "kind": "size", "widths": { "0": null }, "heights": { "0": null } },
        { "kind": "merges", "add": [[12, 0, 13, 1]], "remove": [[8, 0, 10, 1]] },
        { "kind": "hidden", "rows": { "1": true, "11": true }, "columns": { "2": true } },
        { "kind": "freeze", "top": 0, "left": 0, "rows": 1, "columns": 2 },
        { "kind": "hidden", "rows": { "1": false, "11": false }, "columns": { "2": false } },
        { "kind": "freeze", "top": 0, "left": 0, "rows": 0, "columns": 0 },
        { "kind": "rows", "at": 1, "count": 2 },
        { "kind": "columns", "at": 1, "count": -1 },
    ]);
    let mut edits = on_sheet.as_array().unwrap().clone();
    for edit in &mut edits {
        edit["sheet"] = json!("1");
    }
    edits.push(ops(json!([
        { "op": "addSheet", "name": "Mine" },
        { "op": "removeSheet", "sheet": "Chart" },
    ])));
    let renamed = json!({ "op": "renameSheet", "sheet": "Mine", "name": "Ann's & Bob's" });
    edits.push(ops(json!([renamed])));
    for edit in edits {
        open.edit(edit);
        file = save(&mut open, &file);
    }
    let xml = part(&file, SHEET);
    for gone in ["hidden", "<cols", "<pane"] {
        assert!(!xml.contains(gone), "{xml}");
    }
}

#[test]
fn a_shared_formula_outlives_the_cell_that_holds_it() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([look("B3", json!({ "bold": true }))])));
    let styled = save(&mut open, &file);
    let holder = r#"<f t="shared" ref="B3:B4" si="0">A3*2</f>"#;
    assert!(part(&styled, SHEET).contains(holder));
    open.edit(ops(json!([calculate("B3", "A3*3")])));
    let new = save(&mut open, &styled);
    assert!(!part(&new, SHEET).contains("shared"));
    assert_eq!(formula(&read(&new), "Data", "B3"), "A3*3");
    assert_eq!(formula(&read(&new), "Data", "B4"), "A4*2");
}

#[test]
fn a_save_without_results_asks_the_program_that_opens_it_for_them() {
    let new = tabs(&[(1, "Data", 2.0)]);
    let cells = r#"<worksheet><sheetData><row r="1"><c r="A1"><v>2</v></c><c r="B1"><f>A1*2</f><v>4</v></c></row></sheetData></worksheet>"#;
    let asking = r#"<calcPr fullCalcOnLoad="1"/>"#;
    let with_id = r#"<calcPr calcId="191029"/>"#;
    let asking_with_id = r#"<calcPr fullCalcOnLoad="1" calcId="191029"/>"#;
    for (before, asked) in [("", asking), (with_id, asking_with_id)] {
        let workbook = |properties: &str| {
            part(&new, WORKBOOK).replace("</sheets>", &format!("</sheets>{properties}"))
        };
        let file = with(&new, &[(SHEET, cells), (WORKBOOK, &workbook(before))]);
        let mut open = Open::<Xlsx>::new(&file);
        open.edit(ops(json!([set("A1", 3)])));
        let late = crate::write::write(open.model(), &file, Duration::ZERO).unwrap();
        assert_eq!(part(&late, WORKBOOK), workbook(asked));
        assert!(part(&late, SHEET).contains("<f>A1*2</f></c>"));
        // An agent does not get the old result for the new one either.
        let read = Query::read(Some("Data!B1"));
        let answer = crate::ops::answer(open.model(), &read, Duration::ZERO);
        assert!(answer["sheets"][0]["cells"][0]["value"].is_null());
        assert!(answer["problem"].is_string());
        let done = open.save(&late);
        assert_eq!(part(&done, WORKBOOK), workbook(before));
        assert!(part(&done, SHEET).contains("<f>A1*2</f><v>6</v>"));
    }
}

#[test]
fn lines_that_move_take_along_what_points_at_them() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    let bold = json!({ "bold": true });
    open.edit(ops(json!([look("B1:B1048576", bold.clone())])));
    let frozen = json!({ "top": 0, "left": 0, "rows": 2, "columns": 0 });
    open.edit(change("freeze", "1", frozen));
    let hidden = json!({ "rows": { "2": true }, "columns": { "1": true } });
    open.edit(change("hidden", "1", hidden));
    open.edit(ops(json!([
        lines("insertRows", 1, 2),
        lines("insertColumns", 1, 1)
    ])));
    open.edit(ops(json!([set("C20", 1)])));
    let new = save(&mut open, &file);
    let xml = part(&new, SHEET);
    for there in [
        r#"<c r="C20" s="2"><v>1</v></c>"#,
        r#"<pane ySplit="4" topLeftCell="A5""#,
        r#"<col min="3" max="3" style="2" hidden="1"/>"#,
        r#"<row r="4" s="1" customFormat="1" ht="33" customHeight="1"><c r="A4"><v>3</v></c></row>"#,
        r#"<row r="5" hidden="1"><c r="A5"><f>A1+A4</f><v>5</v></c>"#,
        r#"<c r="A7" t="d"><v>2026-10-12T10:11:12.123</v></c>"#,
        r#"<mergeCell ref="A11:C13"/>"#,
        r#"sqref="A4:A5 C6""#,
        r#"<hyperlink ref="A4" r:id="rId1"/>"#,
    ] {
        assert!(xml.contains(there), "{there} in {xml}");
    }
    assert!(part(&new, WORKBOOK).contains(">Data!$A$4:$A$5<"));
    // A merged block shrinks when its first line goes.
    open.edit(ops(json!([lines("deleteRows", 10, 1)])));
    let shrunk = save(&mut open, &new);
    assert!(part(&shrunk, SHEET).contains(r#"<mergeCell ref="A11:C12"/>"#));
    // Nothing falls off the end of the sheet.
    open.edit(ops(json!([look("XFD1:XFD1048576", bold)])));
    let push = ops(json!([lines("insertColumns", 0, 1)]));
    assert_eq!(open.refused(open.rev(), push), RefusedReason::Invalid);
}

#[test]
fn a_new_look_leaves_the_looks_of_the_file_as_they_are() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([look("A2", json!({ "strike": true }))])));
    let new = save(&mut open, &file);
    let (before, after) = (read(&file).looks, read(&new).looks);
    assert_eq!(after[..before.len()], before);
    let xml = part(&new, STYLES);
    for unknown in [
        r#"<scheme val="minor"/>"#,
        r#"quotePrefix="1""#,
        "<dxf><font><b/>",
    ] {
        assert!(xml.contains(unknown), "{xml}");
    }

    // The editors of the others file a new look under the number that it gets here.
    let mut model = read(&file);
    let changes = json!([
        { "kind": "format", "sheet": "1", "range": [0, 0, 0, 0], "look": { "italic": true } },
        { "kind": "columnStyle", "sheet": "1", "column": 2, "look": { "bold": true } },
    ]);
    for change in changes.as_array().unwrap() {
        let made = serde_json::from_value(change.clone()).unwrap();
        let made = Xlsx::apply(&mut model, made, &[], &mut Assets::default()).unwrap();
        let number = json!(made)["style"].as_u64().unwrap();
        assert_eq!(json!(model.looks[number as usize]), change["look"]);
    }

    // A workbook can come without looks.
    let mut edits = Edits::open(&file).unwrap();
    edits.unrelate(WORKBOOK, "rId2");
    edits.remove(STYLES);
    let bare = edits.finish().unwrap().unwrap();
    let bare = with(&bare, &[(SHEET, &CELLS.replace(r#" s="1""#, ""))]);
    let mut open = Open::<Xlsx>::new(&bare);
    open.edit(ops(json!([look("A2", json!({ "bold": true }))])));
    let new = save(&mut open, &bare);
    assert_eq!(changed_parts(&bare, &new), [TYPES, LINKS, STYLES, SHEET]);
    let model = read(&new);
    let is_bold = |name: &str| {
        let style = cell(&model, "Data", name).style.unwrap_or(0);
        model.looks[style as usize].bold
    };
    assert_eq!((is_bold("A1"), is_bold("A2")), (false, true));
}

#[test]
fn a_look_from_outside_never_takes_the_place_of_one_from_here() {
    let file = book();
    // Each side gave the next free number to a look of its own.
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([look("B1:B1048576", json!({ "italic": true }))])));
    let mut other = Open::<Xlsx>::new(&file);
    other.edit(ops(json!([look("A2", json!({ "underline": true }))])));
    let written = other.save(&file);
    assert!(open.outside(&written));
    let model = read(&save(&mut open, &written));
    let look_of = |name: &str| {
        let style = cell(&model, "Data", name).style.unwrap();
        model.looks[style as usize].clone()
    };
    assert!(look_of("B1").italic);
    assert!(look_of("A2").underline);

    // The other program gave another look to a number that the editor uses.
    let blue = LOOKS.replace("FFFF0000", "FF0000FF");
    let blue = with(&file, &[(STYLES, &blue)]);
    let painted = json!([{ "row": 1, "column": 0, "style": 1 }]);
    let painted = change("cells", "1", json!({ "cells": painted }));
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(painted.clone());
    assert!(!open.outside(&blue));
    let mut open = Open::<Xlsx>::new(&file);
    assert!(open.outside(&blue));
    assert_eq!(open.refused(0, painted), RefusedReason::Behind);
}

#[test]
fn the_dates_of_a_workbook_count_from_its_own_year() {
    let file = book();
    let properties = r#"<workbookPr date1904="1"/><sheets>"#;
    let from_1904 = part(&file, WORKBOOK).replace("<sheets>", properties);
    let from_1904 = with(&file, &[(WORKBOOK, &from_1904)]);
    for (file, day) in [(&file, 40729.0), (&from_1904, 39267.0)] {
        let mut open = Open::<Xlsx>::new(file);
        open.edit(ops(json!([
            set("C1", day),
            calculate("C2", "YEAR(C1)"),
            calculate("C3", "DATE(2011,7,5)"),
            calculate("C4", "YEAR(A5)"),
        ])));
        let model = read(&save(&mut open, file));
        assert_eq!(number(&model, "Data", "C2"), Some(2011.0));
        assert_eq!(number(&model, "Data", "C3"), Some(day));
        assert_eq!(number(&model, "Data", "C4"), Some(2026.0));
    }
    // A write with a look that is not there goes in with neither its year nor its values.
    let broken = CELLS.replace(r#"<c r="A2"><v>3"#, r#"<c r="A2" s="99"><v>42"#);
    let mut open = Open::<Xlsx>::new(&file);
    assert!(!open.outside(&with(&from_1904, &[(SHEET, &broken)])));
    assert_same(open.model(), &read(&file));
    assert!(open.outside(&from_1904));
    // The editor and an agent have to know it too.
    let read = Xlsx::query(open.model(), Query::read(None));
    for shown in [Xlsx::snapshot(open.model()).0, read.0] {
        assert_eq!(shown["date1904"], true);
    }
}

#[test]
fn a_renamed_sheet_keeps_its_references_and_a_removed_one_lends_them_to_no_other() {
    let file = book();
    let quoted = part(&file, WORKBOOK).replace(r#"name="Data""#, "name = 'D&#97;ta'");
    let cells = CELLS.replace("A1+A2", "data!A1+'Data'!A2");
    let file = with(&file, &[(WORKBOOK, &quoted), (SHEET, &cells)]);
    let mut open = Open::<Xlsx>::new(&file);
    let rename = |name: &str| json!({ "op": "renameSheet", "sheet": "Data", "name": name });
    let long = "x".repeat(32);
    for name in ["cHART", "  ", "Bad/Name", "'End", "History", &*long] {
        let refused = open.refused(0, ops(json!([rename(name)])));
        assert_eq!(refused, RefusedReason::Invalid);
    }
    let budget = json!({ "op": "addSheet", "name": "Budget" });
    open.edit(ops(json!([budget])));
    open.edit(ops(json!([
        calculate("C1", "SUM(Budget!A1:B2)+Budget!B3"),
        rename("O'Neil & Co"),
    ])));
    let new = save(&mut open, &file);
    let model = read(&new);
    let ours = "O'Neil & Co";
    assert_eq!(names(&model), [ours, "Chart", "Budget"]);
    assert_eq!(model.names[0].text, "'O''Neil & Co'!$A$2:$A$3");
    let sum = "'O''Neil & Co'!A1+'O''Neil & Co'!A2";
    assert_eq!(formula(&model, ours, "A3"), sum);
    open.edit(ops(json!([{ "op": "removeSheet", "sheet": "Budget" }])));
    open.edit(ops(json!([budget])));
    let model = read(&save(&mut open, &new));
    assert_eq!(formula(&model, ours, "C1"), "SUM(#REF!)+#REF!");
}

#[test]
fn a_removed_sheet_leaves_no_part_and_a_local_name_stays_with_its_sheet() {
    let file = tabs(&[(1, "Data", 1.0)]);
    let defined = r#"</sheets><definedNames><definedName name="Top" localSheetId="0">Data!$A$2</definedName><definedName name="All">Data!$A$1</definedName></definedNames>"#;
    let workbook = part(&file, WORKBOOK).replace("</sheets>", defined);
    let file = with(&file, &[(WORKBOOK, &workbook)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "new", "index": 0, "name": "Overview" }));
    let new = save(&mut open, &file);
    let added = "xl/worksheets/sheetN2.xml";
    assert_eq!(changed_parts(&file, &new), [TYPES, LINKS, WORKBOOK, added]);
    let model = read(&new);
    assert_eq!(names(&model), ["Overview", "Data"]);
    assert_eq!(model.names[0].sheet_number, Some(1));
    open.edit(ops(json!([{ "op": "removeSheet", "sheet": "Data" }])));
    let gone = open.save(&new);
    assert_eq!(changed_parts(&new, &gone), [TYPES, LINKS, WORKBOOK, SHEET]);
    let left = read(&gone).names;
    assert_eq!(left.len(), 1);
    assert_eq!((&*left[0].name, &*left[0].text), ("All", "#REF!"));
}

#[test]
fn a_late_edit_never_lands_on_another_sheet_or_cell() {
    // A tab can have the number of another one as its name.
    let mut open = Open::<Xlsx>::new(&tabs(&[(1, "Data", 2.0), (2, "1", 3.0)]));
    let place = Xlsx::query_place(open.model(), &Query::read(Some("1!A1")));
    assert_eq!(place.unwrap()["sheet"], "2");
    open.edit(ops(
        json!([{ "op": "renameSheet", "sheet": "1", "name": "Notes" }]),
    ));
    let late = json!({ "op": "setCell", "sheet": "1", "cell": "A1", "value": 90 });
    assert_eq!(open.refused(0, ops(json!([late]))), RefusedReason::Behind);
    assert_eq!(open.change(0, ops(json!([set("B1", 5)]))), None);

    let mut open = Open::<Xlsx>::new(&book());
    open.edit(ops(json!([set("B2", 42)])));
    // The editor makes a change again that is only behind. It has to give up a deletion of newer cells.
    let without_row = |at: u32| change("rows", "1", json!({ "at": at, "count": -1 }));
    assert_eq!(open.refused(0, without_row(1)), RefusedReason::Invalid);
    let without_column = ops(json!([lines("deleteColumns", 1, 1)]));
    assert_eq!(open.refused(0, without_column), RefusedReason::Behind);
    let paste = ops(json!([
        { "op": "setRange", "sheet": "Data", "start": "A1", "rows": [[3, null], [5]] },
    ]));
    assert_eq!(open.change(0, paste.clone()), None);
    assert_eq!(number(open.model(), "Data", "B2"), Some(42.0));

    let clear = |range: &str| ops(json!([{ "op": "clearRange", "sheet": "Data", "range": range }]));
    let base = open.rev();
    open.edit(clear("A2:C3"));
    for late in [paste, clear("C3:F9"), ops(json!([set("C3", true)]))] {
        assert_eq!(open.refused(base, late), RefusedReason::Behind);
    }
    assert_eq!(open.change(base, clear("D1:D4")), None);
    let base = open.rev();
    open.edit(without_row(9));
    assert_eq!(open.refused(base, put("1", 0, 0, 1)), RefusedReason::Behind);
}

#[test]
fn a_change_that_the_file_cannot_hold_or_only_the_host_makes_is_refused_as_a_whole() {
    let mut open = Open::<Xlsx>::new(&book());
    let red = json!([{ "row": 0, "column": 0, "look": { "fill": "FF3322" } }]);
    let red = json!({ "kind": "cells", "sheet": "1", "cells": red });
    let date = json!([{ "row": 0, "column": 0, "value": "2026-10-12", "isoDate": true }]);
    let changes = json!([
        { "kind": "cells", "sheet": "1", "cells": [{ "row": 1_048_576, "column": 0, "value": 1 }] },
        { "kind": "cells", "sheet": "1", "cells": [{ "row": 0, "column": 0, "style": 99 }] },
        { "kind": "size", "sheet": "1", "widths": { "16384": 10 } },
        { "kind": "size", "sheet": "1", "widths": { "0": 10 }, "heights": { "1048576": 25 } },
        { "kind": "merges", "sheet": "1", "add": [[0, 0, 1, 16384]] },
        { "kind": "merges", "sheet": "1", "add": [[8, 1, 7, 2]] },
        // The second sheet is a chart.
        { "kind": "cells", "sheet": "2", "cells": [{ "row": 0, "column": 0, "value": 1 }] },
        { "kind": "rows", "sheet": "2", "at": 0, "count": 1 },
        { "kind": "ops", "ops": [{ "op": "addSheet", "name": "dATA" }] },
        // More cells than one edit may touch, and other changes that cannot go in after one that can.
        { "kind": "ops", "ops": [set("A1", false), look("A2:XFD1048576", json!({}))] },
        { "kind": "ops", "ops": [look("A2:A1048576", json!({})), look("B1:B4", json!({}))] },
        { "kind": "group", "changes": [red, { "kind": "clear", "sheet": "9", "range": [0, 0, 1, 1] }] },
        { "kind": "group", "changes": [
            red, { "kind": "removeSheet", "sheet": "1" }, { "kind": "removeSheet", "sheet": "2" },
        ] },
        // These come only with a write of another program.
        { "kind": "cells", "sheet": "1", "cells": date },
        { "kind": "dateSystem", "date1904": true },
        { "kind": "styles", "first": 0, "end": 1, "looks": [{}] },
        { "kind": "workbook", "order": [2, 1] },
        { "kind": "addSheet", "id": "9", "name": "New", "source": { "number": 9, "chart": false } },
    ]);
    for change in changes.as_array().unwrap() {
        assert_eq!(open.refused(0, change.clone()), RefusedReason::Invalid);
    }
}

#[test]
fn an_outside_write_and_an_edit_from_here_both_stay_unless_they_meet() {
    let file = book();
    let written = |edit: Json| {
        let mut other = Open::<Xlsx>::new(&file);
        other.edit(edit);
        other.save(&file)
    };
    let rewritten = |changes: &[(&str, &str)]| {
        let mut workbook = part(&file, WORKBOOK);
        for (old, new) in changes {
            workbook = workbook.replace(old, new);
        }
        with(&file, &[(WORKBOOK, &workbook)])
    };
    let b2 = written(ops(json!([set("B2", 77)])));
    let width = |width: u32| change("size", "1", json!({ "widths": { "0": width } }));
    let added = |name: &str| ops(json!([{ "op": "addSheet", "name": name }]));
    let renamed = json!({ "op": "renameSheet", "sheet": "Data", "name": "Theirs" });
    let from_1904 = rewritten(&[("<sheets>", r#"<workbookPr date1904="1"/><sheets>"#)]);
    let data = r#"<sheet name="Data" sheetId="1" r:id="rId1"/>"#;
    let reordered = rewritten(&[
        (data, ""),
        ("</sheets>", &format!("{data}</sheets>")),
        ("$A$2:$A$3", "$A$1"),
    ]);
    for (here, there, meet) in [
        (put("1", 0, 2, 55), &b2, false),
        (put("1", 1, 1, 11), &b2, true),
        (
            change("rows", "1", json!({ "at": 0, "count": 2 })),
            &b2,
            true,
        ),
        (
            change("clear", "1", json!({ "range": [0, 0, 3, 3] })),
            &b2,
            true,
        ),
        (added("Mine"), &b2, false),
        (added("Mine"), &written(added("Theirs")), true),
        (put("1", 0, 2, 55), &written(width(25)), false),
        (width(9), &written(width(25)), true),
        (put("1", 0, 2, 55), &reordered, false),
        (put("1", 0, 2, 55), &written(ops(json!([renamed]))), true),
        // The same number is another day when the years count from 1904.
        (put("1", 0, 2, "text"), &from_1904, false),
        (put("1", 0, 2, 40729), &from_1904, true),
    ] {
        let mut open = Open::<Xlsx>::new(&file);
        open.edit(here.clone());
        assert_eq!(open.outside(there), !meet, "{here}");
        // As if the edit had been made in the written file, or as if nothing had been written.
        let mut expected = Open::<Xlsx>::new(if meet { &file } else { there });
        expected.edit(here);
        assert_same(expected.model(), open.model());
        if !meet {
            save(&mut open, there);
        }
    }
}

#[test]
fn a_tab_keeps_its_own_cells_whatever_numbers_excel_and_the_editor_give_it() {
    let three = [(1, "First", 10.0), (2, "Data", 20.0), (3, "Third", 30.0)];
    for outside in [&[three[1], three[0], three[2]][..], &three[1..]] {
        let mut open = Open::<Xlsx>::new(&tabs(&three));
        open.edit(ops(json!([set("A5", 7)])));
        let file = tabs(outside);
        assert!(open.outside(&file));
        let model = read(&open.save(&file));
        let sheets = model.sheets.iter();
        let found = sheets.map(|sheet| (&*sheet.name, number(&model, &sheet.name, "A1")));
        let expected = outside.iter().map(|(_, name, value)| (*name, Some(*value)));
        assert!(found.eq(expected));
        assert_eq!(number(&model, "Data", "A5"), Some(7.0));
    }

    // The editor made the tab, so it knows it by another id than the number in the file.
    let file = tabs(&[(1, "Data", 1.0)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "k9a8s7d6", "name": "Mine" }));
    open.edit(put("k9a8s7d6", 0, 0, 99));
    let new = save(&mut open, &file);
    open.rotate(&new);
    let renumbered = tabs(&[(1, "Data", 1.0), (2, "Mine", 98.0)]);
    assert!(open.outside(&renumbered));
    open.edit(put("k9a8s7d6", 4, 0, 7));
    let new = save(&mut open, &renumbered);
    assert_eq!(number(&read(&new), "Mine", "A1"), Some(98.0));
    assert_eq!(number(&read(&new), "Mine", "A5"), Some(7.0));

    // It goes, and a program that never saw it gives its number to a tab of its own.
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "k9a8s7d6", "name": "Mine" }));
    open.edit(put("k9a8s7d6", 0, 0, 99));
    let new = save(&mut open, &file);
    open.edit(change("removeSheet", "k9a8s7d6", json!({})));
    open.save(&new);
    let theirs = ops(json!([{ "op": "addSheet", "name": "Theirs" }]));
    let mut other = Open::<Xlsx>::new(&file);
    other.edit(theirs.clone());
    assert!(open.outside(&other.save(&file)));
    assert_eq!(names(open.model()), ["Data", "Theirs"]);
    assert_eq!(open.model().sheets[1].id, "2");

    // An agent's tab has the id 2 and the number 3, and Excel gives the free number 2 to another one.
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(json!({ "kind": "addSheet", "id": "short-lived", "name": "Mine" }));
    open.edit(change("removeSheet", "short-lived", json!({})));
    open.edit(theirs);
    let new = save(&mut open, &file);
    let entry = r#"<sheet name="Excel's" sheetId="2" r:id="rId9"/></sheets>"#;
    let workbook = part(&new, WORKBOOK).replace("</sheets>", entry);
    let links = part(&new, LINKS);
    let links = with_relationship(&links, "rId9", "worksheet", "worksheets/sheet9.xml");
    let parts = [
        (WORKBOOK, &*workbook),
        (LINKS, &links),
        (
            "xl/worksheets/sheet9.xml",
            "<worksheet><sheetData/></worksheet>",
        ),
    ];
    assert!(open.outside(&with(&new, &parts)));
    let sheets = open.model().sheets.iter();
    let sheets: Vec<_> = sheets.map(|sheet| (&*sheet.name, sheet.number)).collect();
    assert_eq!(sheets, [("Data", 1), ("Theirs", 3), ("Excel's", 2)]);
    assert_eq!(open.model().sheet("2").unwrap().name, "Theirs");
}

#[test]
fn a_file_can_have_names_that_an_edit_cannot_choose_but_no_sheet_that_cannot_be_read() {
    let long = "A sheet longer than thirty-one characters";
    let mut open = Open::<Xlsx>::new(&tabs(&[(1, "Data", 2.0)]));
    let file = tabs(&[
        (1, "Data", 2.0),
        (2, "History", 3.0),
        (3, "data", 4.0),
        (4, long, 5.0),
    ]);
    assert!(open.outside(&file));
    open.edit(ops(json!([
        { "op": "addSheet", "name": "Notes" },
        { "op": "setCell", "sheet": "History", "cell": "A1", "value": 42 },
    ])));
    let model = read(&open.save(&file));
    assert_eq!(names(&model), ["Data", "History", "data", long, "Notes"]);
    assert_eq!(number(&model, "History", "A1"), Some(42.0));

    // A sheet without its part is not a deleted one.
    let entry = r#"<sheet name="Other" sheetId="9" r:id="rId9"/></sheets>"#;
    let workbook = part(&file, WORKBOOK).replace("</sheets>", entry);
    let unlinked = with(&file, &[(WORKBOOK, &workbook)]);
    let links = part(&file, LINKS);
    let links = with_relationship(&links, "rId9", "worksheet", "worksheets/sheet9.xml");
    let linked = with(&unlinked, &[(LINKS, &links)]);
    for broken in [unlinked, linked] {
        assert!(Xlsx::read(&broken, &mut Assets::default()).is_err());
    }
}

#[test]
fn csv_keeps_identifiers_and_words_over_several_lines() {
    let csv = "00091,\"One,\r\n\"\"two\"\"\",10.75\r\n12345678901234567,End,4";
    let model = read(&crate::new_file(Some(("csv", csv))).unwrap());
    let text = |words: &str| Some(Value::Text(words.to_owned()));
    assert_eq!(cell(&model, "Sheet1", "A1").value, text("00091"));
    assert_eq!(cell(&model, "Sheet1", "B1").value, text("One,\n\"two\""));
    assert_eq!(number(&model, "Sheet1", "C1"), Some(10.75));
    assert_eq!(
        cell(&model, "Sheet1", "A2").value,
        text("12345678901234567")
    );
}
