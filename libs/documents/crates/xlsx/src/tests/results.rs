use super::{follow::rich_book, *};
use crate::Part;

/// The book with these formulas from B8 on, and the results that Excel gave them.
fn book_with_results(formulas: &[(&str, f64)]) -> Vec<u8> {
    let file = rich_book();
    let cells = formulas
        .iter()
        .zip('B'..)
        .map(|((formula, result), column)| {
            let formula = formula.replace('"', "&quot;");
            format!(r#"<c r="{column}8"><f>{formula}</f><v>{result}</v></c>"#)
        });
    let row = format!(
        r#"<row r="8">{}</row></sheetData>"#,
        cells.collect::<String>()
    );
    let name = r#"</sheets><definedNames><definedName name="Amounts">Table1[Amount]</definedName><definedName name="Rate">3</definedName></definedNames>"#;
    let parts = [
        (SHEET, part(&file, SHEET).replace("</sheetData>", &row)),
        (WORKBOOK, part(&file, WORKBOOK).replace("</sheets>", name)),
    ];
    with(
        &file,
        &parts.each_ref().map(|(name, text)| (*name, &**text)),
    )
}

/// The results from B8 on, as an agent reads them.
fn told(open: &Open<Xlsx>) -> Vec<Json> {
    let answer = Xlsx::read_out(open.model(), &Part::named(Some("Data!B8:Z8")));
    let cells = answer["sheets"][0]["cells"].as_array().unwrap().iter();
    cells.map(|cell| cell["value"].clone()).collect()
}

/// The results that the file itself has.
fn written(file: &[u8], count: usize) -> Vec<Json> {
    let model = read(file);
    let cells = ('B'..)
        .take(count)
        .map(|column| cell(&model, "Data", &format!("{column}8")));
    cells.map(|cell| json!(cell.value)).collect()
}

fn asks(file: &[u8]) -> bool {
    part(file, WORKBOOK).contains(r#"fullCalcOnLoad="1""#)
}

#[test]
fn a_formula_over_a_table_has_the_right_result_everywhere() {
    // With an amount of 2 for Ana, and with one of 9.
    let formulas = [
        ("IFERROR(SUM(Table1[Amount]),0)", 5.0, 12.0),
        (
            r#"INDEX(Table1[Amount],MATCH("Ana",Table1[Name],0))"#,
            2.0,
            9.0,
        ),
        ("SUM(table1[[#All],[Name]:[amount]])", 5.0, 12.0),
        (r#"VLOOKUP("Ana",Table1[],2,FALSE)"#, 2.0, 9.0),
        (
            "ROWS(Table1)+COUNTA(Table1[[#Headers],[Name]:[Note]])",
            5.0,
            5.0,
        ),
        ("SUM(Amounts)", 5.0, 12.0),
        ("B8*2", 10.0, 24.0),
    ];
    let before = formulas.map(|(_, result, _)| json!(result));
    let after = formulas.map(|(_, _, result)| json!(result));
    let file = book_with_results(&formulas.map(|(formula, result, _)| (formula, result)));
    let mut open = Open::<Xlsx>::new(&file);
    // Nobody touched it.
    assert_eq!(told(&open), before);
    open.edit(ops(json!([
        set("C3", 9),
        calculate("D3", "Table1[[#This Row],[Amount]]*2"),
    ])));
    assert_eq!(told(&open), after);
    let edited = open.save(&file);
    assert_eq!(
        (written(&edited, 7), asks(&edited)),
        (after.to_vec(), false)
    );
    assert_eq!(number(&read(&edited), "Data", "D3"), Some(18.0));
    // The table goes along with its cells, also before the next save.
    open.edit(ops(json!([
        lines("insertRows", 3, 2),
        lines("insertColumns", 2, 1),
        set("D5", 100)
    ])));
    let sum = |open: &Open<Xlsx>| {
        let answer = Xlsx::read_out(open.model(), &Part::named(Some("Data!B10")));
        answer["sheets"][0]["cells"][0]["value"].clone()
    };
    assert_eq!(sum(&open), 112.0);
    let moved = open.save(&edited);
    assert_eq!(number(&read(&moved), "Data", "B10"), Some(112.0));
}

#[test]
fn a_page_that_opens_after_an_edit_has_the_results_of_the_file() {
    // The file says something else about A6 than the calculator, as another program can.
    let known = [("SUM(C3:C4)", 5.0), ("B8*2", 10.0), ("LEN(A6)", 99.0)];
    let file = book_with_results(&known);
    let mut open = Open::<Xlsx>::new(&file);
    let shown = |open: &mut Open<Xlsx>| {
        let row = &open.opened()["sheets"][0]["cells"]["7"];
        ["1", "2", "3"].map(|column| row[column]["value"].clone())
    };
    assert_eq!(shown(&mut open), [json!(5.0), json!(10.0), json!(99.0)]);
    open.edit(ops(json!([set("C3", 9)])));
    let results = [json!(12.0), json!(24.0), json!(99.0)];
    assert_eq!(shown(&mut open), results);
    let saved = open.save(&file);
    assert_eq!(written(&saved, 3), results);
    assert_eq!(shown(&mut open), results);
    let sheet = part(&saved, SHEET).replace("<v>99</v>", "<v>98</v>");
    let outside = with(&saved, &[(SHEET, &*sheet)]);
    assert!(open.outside(&outside));
    assert_eq!(shown(&mut open), [json!(12.0), json!(24.0), json!(98.0)]);
    open.edit(ops(json!([set("C3", 10)])));
    let results = [json!(13.0), json!(26.0), json!(98.0)];
    assert_eq!(shown(&mut open), results);
    let saved = open.save(&outside);
    open.rotate(&saved);
    assert_eq!(shown(&mut open), results);
}

#[test]
fn a_file_that_asks_for_its_results_has_them_from_the_start() {
    // XlsxWriter writes 0 for each result and asks the program that opens the file for all of them.
    let written_by_a_script = |amount: u32| {
        let file = book_with_results(&[("SUM(C3:C4)", 0.0), ("B8*2", 0.0)]);
        let ask = r#"</definedNames><calcPr calcId="124519" fullCalcOnLoad="1"/>"#;
        let workbook = part(&file, WORKBOOK).replace("</definedNames>", ask);
        let sheet = part(&file, SHEET).replace("<v>2</v>", &format!("<v>{amount}</v>"));
        with(&file, &[(WORKBOOK, &*workbook), (SHEET, &*sheet)])
    };
    let file = written_by_a_script(2);
    let mut open = Open::<Xlsx>::new(&file);
    let shown = |open: &mut Open<Xlsx>| {
        let row = &open.opened()["sheets"][0]["cells"]["7"];
        ["1", "2"].map(|column| row[column]["value"].clone())
    };
    assert_eq!(shown(&mut open), [json!(5.0), json!(10.0)]);
    // The script runs again while the sheet is open.
    let again = written_by_a_script(4);
    assert!(open.outside(&again));
    assert_eq!(shown(&mut open), [json!(7.0), json!(14.0)]);
    open.edit(ops(json!([set("A6", "Note")])));
    let saved = open.save(&again);
    assert_eq!(
        (written(&saved, 2), asks(&saved)),
        (vec![json!(7.0), json!(14.0)], false)
    );
}

#[test]
fn text_positions_in_the_saved_file_match_the_sheet_after_an_edit() {
    let file = book_with_results(&[
        ("LEN(A6)", 0.0),
        ("LENB(A6)", 0.0),
        (r#"SEARCH("!",A6)"#, 0.0),
        (r#"SEARCHB("!",A6)"#, 0.0),
        (r#"IFERROR(SEARCH("?!",A6),0)"#, 0.0),
        (r#"MID(A6,FIND("!",A6,9),1)"#, 0.0),
        (r#"REPLACE(A6,LEN(A6),1,".")"#, 0.0),
    ]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([set("A6", "Launch 🚀!")])));
    // SEARCH counts characters. Its wildcard cannot start halfway through an emoji.
    let expected = json!([9.0, 10.0, 9.0, 10.0, 0.0, "!", "Launch 🚀."]);
    assert_eq!(json!(told(&open)), expected);
    assert_eq!(json!(written(&open.save(&file), 7)), expected);
}

#[test]
fn a_formula_that_the_calculator_does_not_know_keeps_the_result_of_the_file() {
    // The calculator has an error for what it does not know, and `IFERROR` would make a result of that. The
    // table has no totals, and the name stands for a number.
    let known = [
        ("IFERROR(SUM(Table1[[#Totals],[Amount]]),0)", 5.0),
        ("IFERROR(C3*Rate,0)", 6.0),
    ];
    let file = book_with_results(&known);
    let mut open = Open::<Xlsx>::new(&file);
    let kept = vec![json!(5.0), json!(6.0)];
    assert_eq!(told(&open), kept);
    open.edit(ops(json!([look("C3", json!({ "bold": true }))])));
    let styled = open.save(&file);
    assert_eq!((written(&styled, 2), asks(&styled)), (kept.clone(), false));
    // Excel knows it, so it works out what an edit changed.
    open.edit(ops(json!([set("C3", 9)])));
    let edited = open.save(&styled);
    assert_eq!((written(&edited, 2), asks(&edited)), (kept, true));

    // A program without this function would lose its result, so nobody is asked.
    let file = book_with_results(&[known[0], (r#"IFERROR(QUOTE("X"),0)"#, 231.5)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([set("C3", 9)])));
    let edited = open.save(&file);
    let kept = vec![json!(5.0), json!(231.5)];
    assert_eq!((written(&edited, 2), asks(&edited)), (kept, false));
}
