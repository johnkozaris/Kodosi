use document::RefusedReason;

use super::*;
use crate::Part;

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
fn a_late_edit_never_lands_on_another_sheet_or_cell() {
    // A tab can have the number of another one as its name.
    let mut open = Open::<Xlsx>::new(&tabs(&[(1, "Data", 2.0), (2, "1", 3.0)]));
    let place = Xlsx::place_of(open.model(), &Part::named(Some("1!A1")));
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
fn an_older_copy_from_another_program_takes_back_no_newer_cell() {
    let file = book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([set("B2", 42)])));
    open.save(&file);
    // The program had read the file before that, and changes another cell.
    let mut other = Open::<Xlsx>::new(&file);
    other.edit(ops(json!([set("C3", 5)])));
    assert!(open.outside(&other.save(&file)));
    assert_eq!(number(open.model(), "Data", "B2"), Some(42.0));
    assert_eq!(number(open.model(), "Data", "C3"), Some(5.0));
}
