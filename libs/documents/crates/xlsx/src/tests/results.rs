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
    let name = r#"</sheets><definedNames><definedName name="Amounts">Table1[Amount]</definedName></definedNames>"#;
    let parts = [
        (SHEET, part(&file, SHEET).replace("</sheetData>", &row)),
        (WORKBOOK, part(&file, WORKBOOK).replace("</sheets>", name)),
    ];
    with(
        &file,
        &parts.each_ref().map(|(name, text)| (*name, &**text)),
    )
}

fn results(file: &[u8], cells: &str) -> Vec<Option<f64>> {
    let model = read(file);
    cells
        .split(' ')
        .map(|cell| number(&model, "Data", cell))
        .collect()
}

fn asks(file: &[u8]) -> bool {
    part(file, WORKBOOK).contains(r#"fullCalcOnLoad="1""#)
}

#[test]
fn a_formula_that_the_calculator_does_not_know_keeps_the_result_of_the_file() {
    // The calculator has an error for what it does not know, and `IFERROR` would make a result of that.
    let known = [
        ("IFERROR(SUM(Table1[Amount]),0)", 5.0),
        ("IFERROR(SUM(Amounts),0)", 5.0),
    ];
    let file = book_with_results(&known);
    let mut open = Open::<Xlsx>::new(&file);
    let answer = Xlsx::read_out(open.model(), &Part::named(Some("Data!B8:C8")));
    let cells = answer["sheets"][0]["cells"].as_array().unwrap();
    assert!(cells.iter().all(|cell| cell["value"] == 5.0), "{answer}");
    open.edit(ops(json!([look("C3", json!({ "bold": true }))])));
    let styled = open.save(&file);
    assert_eq!(
        (results(&styled, "B8 C8"), asks(&styled)),
        (vec![Some(5.0); 2], false)
    );
    // Excel knows it, so it works out what an edit changed.
    open.edit(ops(json!([set("C3", 9)])));
    let edited = open.save(&styled);
    assert_eq!(
        (results(&edited, "B8 C8"), asks(&edited)),
        (vec![Some(5.0); 2], true)
    );

    // A program without this function would lose its result, so nobody is asked.
    let file = book_with_results(&[known[0], (r#"IFERROR(QUOTE("X"),0)"#, 231.5)]);
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([set("C3", 9)])));
    let edited = open.save(&file);
    assert_eq!(
        (results(&edited, "B8 C8"), asks(&edited)),
        (vec![Some(5.0), Some(231.5)], false)
    );
}
