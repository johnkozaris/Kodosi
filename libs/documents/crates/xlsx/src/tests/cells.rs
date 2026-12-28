use std::time::Duration;

use document::RefusedReason;
use package::Edits;

use super::*;
use crate::Part;

#[test]
fn an_edit_changes_its_cell_and_the_results_that_follow_it_and_nothing_else() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    let unedited = Xlsx::write(open.model(), &file, &[], &Assets::default()).unwrap();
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
            { "row": 7, "column": 2, "value": "some text", "look": { "align": "distributed" } },
            { "row": 8, "column": 2, "value": "more text", "look": { "align": "justify" } },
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
        let late = crate::write::write(open.model(), &file, &[], Duration::ZERO).unwrap();
        assert_eq!(part(&late, WORKBOOK), workbook(asked));
        assert!(part(&late, SHEET).contains("<f>A1*2</f></c>"));
        // An agent does not get the old result for the new one either.
        let read = Part::named(Some("Data!B1"));
        let answer = crate::ops::read_out(open.model(), &read, Duration::ZERO);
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
    // Many files give a look to every column up to the last one. Only a cell cannot fall off the end.
    let push = ops(json!([lines("insertColumns", 0, 1)]));
    open.edit(ops(json!([look("XFD1:XFD1048576", bold)])));
    open.edit(push.clone());
    open.edit(ops(json!([set("XFD9", 1)])));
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
    let read = Xlsx::read_out(open.model(), &Part::default());
    for shown in [Xlsx::snapshot(open.model()), read] {
        assert_eq!(shown["date1904"], true);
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

#[test]
fn what_the_editor_does_not_show_of_a_cell_goes_where_the_cell_goes() {
    let words = r#"<r><rPr><b/></rPr><t xml:space="preserve">bold </t></r><r><t>plain</t></r>"#;
    let rows = [
        r#"<row r="1"><c r="A1" t="s"><v>0</v></c>"#,
        &format!(r#"<c r="B1" t="inlineStr"><is>{words}</is></c></row>"#),
        r#"<row r="2"><c r="A2" t="e" vm="1"><v>#VALUE!</v></c>"#,
        r#"<c r="B2" cm="1"><f t="array" ref="B2:B4">C1:C3*2</f><v>0</v></c></row>"#,
    ]
    .concat();
    let data = CELLS.find("<row ").unwrap()..CELLS.find("</sheetData>").unwrap();
    let cells = CELLS.replace(&CELLS[data], &rows);
    let main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    let strings = format!(r#"<sst xmlns="{main}"><si>{words}</si></sst>"#);
    let file = with(
        &book(),
        &[(SHEET, &cells), ("xl/sharedStrings.xml", &strings)],
    );
    let mut open = Open::<Xlsx>::new(&file);
    let green = |name: &str| look(name, json!({ "fill": "00FF00" }));
    open.edit(ops(json!([green("A1"), green("B1"), green("A2")])));
    let styled = save(&mut open, &file);
    let holds = |file: &[u8], xml: &str| {
        let sheet = part(file, SHEET);
        assert!(sheet.contains(xml), "{xml} in {sheet}");
    };
    holds(&styled, r#"<c r="A1" t="s" s="2"><v>0</v></c>"#);
    holds(&styled, &format!("<is>{words}</is>"));
    holds(&styled, r#"t="e" vm="1" s="2"><v>#VALUE!</v>"#);

    open.edit(json!({ "kind": "rows", "sheet": "1", "at": 0, "count": 1 }));
    let moved = save(&mut open, &styled);
    assert_eq!(part(&moved, SHEET).matches(words).count(), 2);
    holds(&moved, r#"<c r="A3" vm="1" s="2" t="e">"#);
    holds(&moved, r#"<c r="B3" cm="1">"#);
    holds(&moved, r#"<f t="array" ref="B3:B5">C2:C4*2</f>"#);

    // Whoever writes in a cell writes all of it.
    open.edit(ops(json!([set("A2", "new words"), set("B3", 5)])));
    let sheet = part(&save(&mut open, &moved), SHEET);
    assert_eq!(sheet.matches(words).count(), 1, "{sheet}");
    assert!(
        !sheet.contains("array") && !sheet.contains("cm="),
        "{sheet}"
    );
}

#[test]
fn a_file_with_a_prefix_before_every_name_stays_one_that_opens() {
    let prefixed = |xml: String| {
        let start = xml.find("?>").map_or(0, |end| end + 2);
        let names = xml[start..].replace('<', "<x:").replace("<x:/", "</x:");
        xml[..start].to_owned() + &names.replace(" xmlns=", " xmlns:x=")
    };
    let book = book();
    let parts = [SHEET, WORKBOOK, STYLES].map(|name| (name, prefixed(part(&book, name))));
    let parts = parts.iter().map(|(name, xml)| (*name, &**xml));
    let file = with(&book, &parts.collect::<Vec<_>>());
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([
        set("C7", "new"),
        look("A1", json!({ "bold": true })),
        { "op": "addSheet", "name": "Mine" },
    ])));
    let frozen = json!({ "top": 0, "left": 0, "rows": 1, "columns": 0 });
    let mut freeze = json!({ "kind": "freeze", "sheet": "1" });
    freeze
        .as_object_mut()
        .unwrap()
        .extend(frozen.as_object().unwrap().clone());
    open.edit(freeze);
    let first = save(&mut open, &file);
    open.edit(json!({ "kind": "rows", "sheet": "1", "at": 1, "count": 1 }));
    let second = save(&mut open, &first);
    for (file, place) in [(&first, "C7"), (&second, "C8")] {
        for name in [SHEET, WORKBOOK, STYLES] {
            let xml = part(file, name);
            let parsed = Document::parse(&xml).unwrap();
            let strays = parsed
                .descendants()
                .filter(|element| element.is_element() && element.tag_name().namespace().is_none());
            assert_eq!(strays.count(), 0, "{name}: {xml}");
        }
        let new = Some(Value::Text("new".to_owned()));
        assert_eq!(cell(&read(file), "Data", place).value, new);
    }
}
