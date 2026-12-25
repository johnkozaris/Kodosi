use super::*;

const DRAWING: &str = "xl/drawings/drawing1.xml";
const CHART: &str = "xl/charts/chart1.xml";
const NOTES: &str = "xl/comments1.xml";
const BOXES: &str = "xl/drawings/vmlDrawing1.vml";
const TABLE: &str = "xl/tables/table1.xml";
const PIVOT: &str = "xl/pivotTables/pivotTable1.xml";
const SOURCE: &str = "xl/pivotCache/pivotCacheDefinition1.xml";
const ORDER: &str = "xl/calcChain.xml";
const SHEET_LINKS: &str = "xl/worksheets/_rels/sheet1.xml.rels";

const AFTER_CELLS: &str = concat!(
    r#"<conditionalFormatting sqref="C3:C4"><cfRule type="expression" priority="1"><formula>C3&gt;$C$6</formula></cfRule></conditionalFormatting>"#,
    r#"<dataValidations count="2"><dataValidation type="list" sqref="D3:D4"><formula1>$B$3:$B$4</formula1></dataValidation>"#,
    r#"<dataValidation type="list" sqref="A3 C1:C1048576"><formula1>"yes,no"</formula1></dataValidation></dataValidations>"#,
    r#"<rowBreaks count="1" manualBreakCount="1"><brk id="4" max="16383" man="1"/></rowBreaks>"#,
    r#"<drawing r:id="rId1"/><legacyDrawing r:id="rId2"/><tableParts count="1"><tablePart r:id="rId4"/></tableParts>"#,
    r#"<extLst><ext uri="{05C60535-1F16-4fd2-B633-F4F36F0B64E0}" xmlns:x14="http://schemas.microsoft.com/office/spreadsheetml/2009/9/main">"#,
    r#"<x14:sparklineGroups xmlns:xm="http://schemas.microsoft.com/office/excel/2006/main"><x14:sparklineGroup><x14:sparklines><x14:sparkline>"#,
    r#"<xm:f>Data!C3:C4</xm:f><xm:sqref>E3</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext></extLst></worksheet>"#,
);
const PICTURES: &str = concat!(
    r#"<xdr:wsDr xmlns:xdr="http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#,
    r#"<xdr:twoCellAnchor><xdr:from><xdr:col>5</xdr:col><xdr:colOff>9</xdr:colOff><xdr:row>2</xdr:row><xdr:rowOff>7</xdr:rowOff></xdr:from>"#,
    r#"<xdr:to><xdr:col>9</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>8</xdr:row><xdr:rowOff>5</xdr:rowOff></xdr:to><xdr:graphicFrame/></xdr:twoCellAnchor>"#,
    r#"<xdr:twoCellAnchor editAs="oneCell"><xdr:from><xdr:col>0</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>"#,
    r#"<xdr:to><xdr:col>3</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>20</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to><xdr:sp textlink="Data!$C$6"/></xdr:twoCellAnchor></xdr:wsDr>"#,
);
const COLUMNS: &str = concat!(
    r#"<table xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" id="1" name="Table1" displayName="Table1" ref="B2:D4" totalsRowShown="0">"#,
    r#"<autoFilter ref="B2:D4"><filterColumn colId="1"><filters><filter val="2"/></filters></filterColumn></autoFilter>"#,
    r#"<tableColumns count="3"><tableColumn id="1" name="Name"/><tableColumn id="2" name="Amount"/><tableColumn id="3" name="Note"/></tableColumns></table>"#,
);

/// A sheet whose cells are named by everything that Excel can put beside them.
pub(super) fn rich_book() -> Vec<u8> {
    let new = tabs(&[(1, "Data", 1.0), (2, "Report", 2.0)]);
    let words = |cell: &str, text: &str| {
        format!(r#"<c r="{cell}" t="inlineStr"><is><t xml:space="preserve">{text}</t></is></c>"#)
    };
    let start = &CELLS[..CELLS.find("<dimension").unwrap()];
    let cells = [
        start,
        r#"<sheetData><row r="2">"#,
        &words("B2", "Name"),
        &words("C2", "Amount"),
        &words("D2", "Note"),
        r#"</row><row r="3">"#,
        &words("B3", "Ana"),
        r#"<c r="C3"><v>2</v></c></row><row r="4">"#,
        &words("B4", "Ben"),
        r#"<c r="C4"><v>3</v></c></row><row r="6"><c r="C6"><f>SUM(C3:C4)</f><v>5</v></c></row></sheetData>"#,
        AFTER_CELLS,
    ]
    .concat();
    let list = |entries: &[(&str, &str, &str)]| {
        let entries = entries.iter();
        let entries: String = entries
            .map(|(id, kind, target)| relationship(id, kind, target))
            .collect();
        format!(r#"<Relationships xmlns="{PACKAGE_RELATIONSHIPS}">{entries}</Relationships>"#)
    };
    let links = with_relationship(&part(&new, LINKS), "rId9", "calcChain", "calcChain.xml");
    let vml = r#"<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>"#;
    let types = part(&new, TYPES).replace("</Types>", &format!("{vml}</Types>"));
    let parts = [
        (SHEET, &*cells),
        (LINKS, &links),
        (TYPES, &types),
        (ORDER, r#"<calcChain><c r="C6" i="1"/></calcChain>"#),
        (
            SHEET_LINKS,
            &list(&[
                ("rId1", "drawing", "../drawings/drawing1.xml"),
                ("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"),
                ("rId3", "comments", "../comments1.xml"),
                ("rId4", "table", "../tables/table1.xml"),
            ]),
        ),
        (DRAWING, PICTURES),
        (
            "xl/drawings/_rels/drawing1.xml.rels",
            &list(&[("rId1", "chart", "../charts/chart1.xml")]),
        ),
        (
            CHART,
            r#"<c:chart xmlns:c="chart"><c:cat><c:f>Data!$B$3:$B$4</c:f></c:cat><c:val><c:f>Data!$C$3:$C$4</c:f></c:val><c:extLst><c:sqref>Data!$C$2</c:sqref></c:extLst></c:chart>"#,
        ),
        (
            NOTES,
            r#"<comments><authors/><commentList><comment ref="C4" authorId="0"/><comment ref="A1" authorId="0"/></commentList></comments>"#,
        ),
        (
            BOXES,
            r#"<xml xmlns:v="v" xmlns:x="x"><v:shape id="one"><x:ClientData ObjectType="Note"><x:Anchor>3, 15, 2, 10, 5, 31, 6, 9</x:Anchor><x:Row>3</x:Row><x:Column>2</x:Column></x:ClientData></v:shape></xml>"#,
        ),
        (TABLE, COLUMNS),
        (
            "xl/worksheets/_rels/sheet2.xml.rels",
            &list(&[("rId1", "pivotTable", "../pivotTables/pivotTable1.xml")]),
        ),
        (
            PIVOT,
            r#"<pivotTableDefinition><location ref="A3:B7"/></pivotTableDefinition>"#,
        ),
        (
            "xl/pivotTables/_rels/pivotTable1.xml.rels",
            &list(&[(
                "rId1",
                "pivotCacheDefinition",
                "../pivotCache/pivotCacheDefinition1.xml",
            )]),
        ),
        (
            SOURCE,
            r#"<pivotCacheDefinition><cacheSource type="worksheet"><worksheetSource ref="B2:D4" sheet="Data"/></cacheSource></pivotCacheDefinition>"#,
        ),
    ];
    with(&new, &parts)
}

/// Checks that a part changed in these places and nowhere else.
fn changed(old: &[u8], new: &[u8], name: &str, places: &[(&str, &str)]) {
    let after_cells = |file: &[u8]| {
        let text = part(file, name);
        let start = text.find("</sheetData>").unwrap_or(0);
        text[start..].to_owned()
    };
    let mut expected = after_cells(old);
    for (from, to) in places {
        assert!(expected.contains(from), "{from} in {expected}");
        expected = expected.replacen(from, to, 1);
    }
    assert_eq!(after_cells(new), expected, "{name}");
}

#[test]
fn whatever_names_a_cell_goes_where_the_cell_goes() {
    let file = rich_book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(change("rows", "1", json!({ "at": 3, "count": 2 })));
    open.edit(change("columns", "1", json!({ "at": 2, "count": 1 })));
    let moved = open.save(&file);
    changed_parts(&file, &moved);
    changed(
        &file,
        &moved,
        SHEET,
        &[
            (r#"sqref="C3:C4""#, r#"sqref="D3:D6""#),
            ("C3&gt;$C$6", "D3&gt;$D$8"),
            (r#"sqref="D3:D4""#, r#"sqref="E3:E6""#),
            ("$B$3:$B$4", "$B$3:$B$6"),
            ("A3 C1:C1048576", "A3 D1:D1048576"),
            (r#"brk id="4""#, r#"brk id="6""#),
            ("Data!C3:C4", "Data!D3:D6"),
            ("<xm:sqref>E3", "<xm:sqref>F3"),
        ],
    );
    changed(
        &file,
        &moved,
        DRAWING,
        &[
            // The chart stands over the new rows and right of the new column.
            ("<xdr:col>5<", "<xdr:col>6<"),
            ("<xdr:col>9<", "<xdr:col>10<"),
            ("<xdr:row>8<", "<xdr:row>10<"),
            ("Data!$C$6", "Data!$D$8"),
        ],
    );
    let ranges = [
        ("Data!$B$3:$B$4", "Data!$B$3:$B$6"),
        ("Data!$C$3:$C$4", "Data!$D$3:$D$6"),
        ("Data!$C$2", "Data!$D$2"),
    ];
    changed(&file, &moved, CHART, &ranges);
    changed(&file, &moved, NOTES, &[("C4", "D6")]);
    let boxed = [
        ("3, 15, 2, 10, 5, 31, 6, 9", "4, 15, 4, 10, 6, 31, 8, 9"),
        ("<x:Row>3", "<x:Row>5"),
        ("<x:Column>2", "<x:Column>3"),
    ];
    changed(&file, &moved, BOXES, &boxed);
    changed(&file, &moved, SOURCE, &[("B2:D4", "B2:E6")]);
    changed(&file, &moved, PIVOT, &[]);

    // The next save finds them in place, whatever else changes, and calls the sheet by its new name.
    open.edit(ops(json!([
        set("D3", 4),
        { "op": "renameSheet", "sheet": "Data", "name": "Q1 sales" },
    ])));
    // A pivot table says itself what stands in each of its lines, so none comes in between.
    open.edit(change("rows", "2", json!({ "at": 4, "count": 1 })));
    open.edit(change("rows", "2", json!({ "at": 0, "count": 1 })));
    let named = open.save(&moved);
    let parts = changed_parts(&moved, &named);
    let report = "xl/worksheets/sheet2.xml";
    assert_eq!(
        parts,
        [CHART, DRAWING, SOURCE, PIVOT, WORKBOOK, SHEET, report]
    );
    let renamed = [("Data!", "'Q1 sales'!"); 3];
    changed(&moved, &named, PIVOT, &[("A3:B7", "A4:B8")]);
    changed(&moved, &named, CHART, &renamed);
    changed(&moved, &named, DRAWING, &renamed[..1]);
    changed(&moved, &named, SHEET, &renamed[..1]);
    changed(&moved, &named, SOURCE, &[(r#""Data""#, r#""Q1 sales""#)]);

    // What stands on lines that go away goes with them. A picture stays.
    open.edit(change("rows", "1", json!({ "at": 1, "count": -7 })));
    let gone = open.save(&named);
    let parts = changed_parts(&named, &gone);
    assert!(parts.contains(&TABLE.to_owned()) && parts.contains(&SHEET_LINKS.to_owned()));
    let xml = part(&gone, SHEET);
    let start = xml.find("</sheetData>").unwrap();
    assert_eq!(
        &xml[start..],
        concat!(
            r#"</sheetData><dataValidations count="1"><dataValidation type="list" sqref="D1:D1048576"><formula1>"yes,no"</formula1></dataValidation></dataValidations>"#,
            r#"<drawing r:id="rId1"/><legacyDrawing r:id="rId2"/></worksheet>"#
        )
    );
    assert!(
        part(&gone, NOTES)
            .ends_with(r#"<commentList><comment ref="A1" authorId="0"/></commentList></comments>"#)
    );
    assert!(!part(&gone, BOXES).contains("shape"));
    assert!(part(&gone, CHART).contains("<c:f>'Q1 sales'!#REF!</c:f>"));
    let picture = part(&gone, DRAWING);
    assert!(picture.contains("<xdr:row>1</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:from>"));
    assert!(picture.contains("<xdr:row>20</xdr:row>"), "{picture}");
}

#[test]
fn another_program_can_write_an_older_copy_in_between() {
    let file = rich_book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(change("rows", "1", json!({ "at": 0, "count": 1 })));
    let moved = open.save(&file);
    changed(&file, &moved, NOTES, &[("C4", "C5"), ("A1", "A2")]);
    // It read the file before that, and saves now with one more note and a cell on another sheet.
    let note = r#"</commentList>"#;
    let notes =
        part(&file, NOTES).replace(note, r#"<comment ref="B9" authorId="0"/></commentList>"#);
    let theirs = part(&file, "xl/worksheets/sheet2.xml").replace("<v>2</v>", "<v>7</v>");
    let theirs = with(
        &file,
        &[(NOTES, &notes), ("xl/worksheets/sheet2.xml", &theirs)],
    );
    assert!(open.outside(&theirs));
    let both = open.save(&theirs);
    let places = [("C4", "C5"), ("A1", "A2"), ("B9", "B10")];
    changed(&theirs, &both, NOTES, &places);
    assert_eq!(number(&read(&both), "Report", "A1"), Some(7.0));
    assert_eq!(formula(&read(&both), "Data", "C7"), "SUM(C4:C5)");
}

#[test]
fn a_table_has_a_name_for_each_column_and_the_cell_above_it_says_the_same() {
    let file = rich_book();
    let mut open = Open::<Xlsx>::new(&file);
    let mut saved = file.clone();
    let mut check = |open: &mut Open<Xlsx>, edit: Json, range: &str, columns: &[(u32, &str)]| {
        open.edit(edit);
        let new = open.save(&saved);
        changed_parts(&saved, &new);
        let xml = part(&new, TABLE);
        let table = Document::parse(&xml).unwrap();
        let table = table.root_element();
        assert_eq!(table.attribute("ref"), Some(range));
        let list = table.last_element_child().unwrap();
        assert_eq!(list.attribute("count"), Some(&*columns.len().to_string()));
        let named = list.children().map(|column| {
            let id = column.attribute("id").unwrap().parse().unwrap();
            (id, column.attribute("name").unwrap())
        });
        assert_eq!(named.collect::<Vec<_>>(), columns);
        let model = read(&new);
        let [top, left, ..] = crate::formula::parse_range(range).unwrap();
        for (column, (_, name)) in (left..).zip(columns) {
            let heading = &model.named("Data").unwrap().cells[&(top, column)];
            assert_eq!(heading.value, Some(Value::Text((*name).to_owned())));
        }
        saved = new;
    };
    let columns = |at: u32, count: i32| change("columns", "1", json!({ "at": at, "count": count }));
    let renamed = ops(json!([set("D2", "Said by"), set("C2", "Said by")]));
    let names = [(1, "Name"), (2, "Said by"), (3, "Said by2")];
    check(&mut open, renamed, "B2:D4", &names);
    let names = [
        (1, "Name"),
        (4, "Column1"),
        (5, "Column2"),
        (2, "Said by"),
        (3, "Said by2"),
    ];
    check(&mut open, columns(2, 2), "B2:F4", &names);
    check(&mut open, columns(0, 1), "C2:G4", &names);
    check(&mut open, columns(1, -3), "B2:D4", &names[2..]);
    // An empty heading gets its name back.
    let cleared = ops(json!([{ "op": "clearRange", "sheet": "Data", "range": "B2:C2" }]));
    check(&mut open, cleared, "B2:D4", &names[2..]);
    // The filter counts from the first column. Without headings there is none.
    let filtered = part(&saved, TABLE);
    assert!(
        filtered.contains(r#"<autoFilter ref="B2:D4"><filterColumn colId="1">"#),
        "{filtered}"
    );
    open.edit(change("rows", "1", json!({ "at": 1, "count": -1 })));
    let headless = part(&open.save(&saved), TABLE);
    assert!(headless.contains(r#" ref="B2:D3""#) && headless.contains(r#" headerRowCount="0""#));
    assert!(!headless.contains("autoFilter"));
}

/// The book with formulas that name columns of its table, wherever a file can have a formula.
fn book_with_named_columns() -> Vec<u8> {
    let file = rich_book();
    let put = |name: &'static str, from: &str, to: &str| {
        let text = part(&file, name);
        assert!(text.contains(from), "{from} in {text}");
        (name, text.replacen(from, to, 1))
    };
    let (_, cells) = put(
        SHEET,
        r#"<c r="C4"><v>3</v></c></row><row r="6">"#,
        r#"<c r="C4"><v>3</v></c><c r="D4"><f>SUBTOTAL(109,[Amount])</f><v>5</v></c></row><row r="6"><c r="A6"><f>SUM(Table1[Amount])+COUNTA(Table1[[#Data],[Note]])</f><v>6</v></c>"#,
    );
    let parts = [
        (SHEET, cells.replace("C3&gt;$C$6", "C3&gt;Table1[Amount]")),
        put(
            "xl/worksheets/sheet2.xml",
            "</row>",
            r#"<c r="B1"><f>SUM(table1[[#All],[amount]:[Note]])&amp;"Table1[Amount]"</f><v>5</v></c></row>"#,
        ),
        put(
            WORKBOOK,
            "</sheets>",
            r#"</sheets><definedNames><definedName name="Amounts">Table1[Amount]</definedName></definedNames>"#,
        ),
        put(CHART, "Data!$C$3:$C$4", "Table1[Amount]"),
        put(
            TABLE,
            r#"name="Note"/>"#,
            r#"name="Note"><calculatedColumnFormula>Table1[[#This Row],[Amount]]*2</calculatedColumnFormula><totalsRowFormula>SUM([Amount])</totalsRowFormula></tableColumn>"#,
        ),
    ];
    let parts = parts.iter().map(|(name, text)| (*name, &**text));
    with(&file, &parts.collect::<Vec<_>>())
}

/// The formulas in the file that name a column, or did so once.
fn named_columns(file: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let sheet = "xl/worksheets/sheet2.xml";
    for name in [SHEET, sheet, WORKBOOK, CHART, TABLE] {
        let xml = part(file, name);
        let parsed = Document::parse(&xml).unwrap();
        let elements = parsed.descendants().filter(package::Xml::is_element);
        let formulas = elements.filter(|element| !["t", "v"].contains(&element.tag_name().name()));
        let texts = formulas.filter_map(|element| element.text());
        found.extend(
            texts
                .filter(|text| text.contains(['[', '#']))
                .map(str::to_owned),
        );
    }
    found
}

#[test]
fn every_formula_follows_the_new_name_of_a_column_and_a_deleted_one_is_gone() {
    let file = book_with_named_columns();
    let mut open = Open::<Xlsx>::new(&file);
    // The name that one column had goes to another one at the same time.
    open.edit(ops(json!([set("C2", "Net [€]"), set("D2", "Amount")])));
    let renamed = open.save(&file);
    changed_parts(&file, &renamed);
    let xml = part(&renamed, TABLE);
    assert!(xml.contains(r#"id="2" name="Net [€]""#) && xml.contains(r#"id="3" name="Amount""#));
    let total = "SUM(Table1[[Net '[€']]])+COUNTA(Table1[[#Data],[Amount]])";
    let everywhere = [
        "SUBTOTAL(109,[[Net '[€']]])",
        total,
        "C3>Table1[[Net '[€']]]",
        r#"SUM(table1[[#All],[Net '[€']]:[Amount]])&"Table1[Amount]""#,
        "Table1[[Net '[€']]]",
        "Table1[[Net '[€']]]",
        "Table1[[#This Row],[Net '[€']]]*2",
        "SUM([[Net '[€']]])",
    ];
    assert_eq!(named_columns(&renamed), everywhere);
    // Who has the book open sees the same, and the next save leaves it so.
    assert_eq!(formula(open.model(), "Data", "A6"), total);
    open.edit(ops(json!([set("A1", 7)])));
    let next = open.save(&renamed);
    assert_eq!(changed_parts(&renamed, &next), [SHEET]);
    assert_eq!(named_columns(&next), everywhere);

    // A formula that lost its column says so in the file. In the open book it keeps its words, so that
    // it works again when someone takes the deletion back.
    open.edit(change("columns", "1", json!({ "at": 2, "count": -1 })));
    let gone = open.save(&next);
    let lost = "SUM(#REF!)+COUNTA(Table1[[#Data],[Amount]])";
    assert_eq!(formula(&read(&gone), "Data", "A6"), lost);
    assert!(
        named_columns(&gone)
            .iter()
            .all(|text| !text.contains("Net"))
    );
    assert_eq!(formula(open.model(), "Data", "A6"), total);
    open.edit(ops(json!([set("A1", 8)])));
    let still = open.save(&gone);
    assert_eq!(formula(&read(&still), "Data", "A6"), lost);
    open.edit(change("columns", "1", json!({ "at": 2, "count": 1 })));
    open.edit(ops(json!([set("C2", "Net [€]")])));
    let back = open.save(&still);
    assert_eq!(formula(&read(&back), "Data", "A6"), total);
}

/// What the page sends when someone takes a deletion back: the line, and what stood in it.
fn taken_back(kind: &str, at: u32, before: &Model) -> Vec<Json> {
    let cells = before.named("Data").unwrap().cells.iter();
    let cells = cells
        .filter(|((row, column), _)| *(if kind == "rows" { row } else { column }) == at)
        .map(|((row, column), cell)| put("1", *row, *column, json!(cell.value)));
    let mut edits = vec![change(kind, "1", json!({ "at": at, "count": 1 }))];
    edits.extend(cells);
    edits
}

#[test]
fn a_deleted_line_that_comes_back_gives_tables_and_names_what_they_had() {
    let names = r#"</sheets><definedNames><definedName name="Plain">Data!$C$3:$C$4</definedName><definedName name="Rate">Data!$C$4</definedName></definedNames>"#;
    let file = rich_book();
    let workbook = part(&file, WORKBOOK).replace("</sheets>", names);
    // The last line of the table is one of its amounts, or their total.
    let totals = COLUMNS.replace(r#"totalsRowShown="0""#, r#"totalsRowCount="1""#);
    for table in [COLUMNS, &totals] {
        let file = with(&file, &[(WORKBOOK, &workbook), (TABLE, table)]);
        let before = read(&file);
        for (kind, at) in [("rows", 1), ("rows", 3), ("columns", 1), ("columns", 3)] {
            for is_saved in [false, true] {
                let mut open = Open::<Xlsx>::new(&file);
                open.edit(change(kind, "1", json!({ "at": at, "count": -1 })));
                let disk = if is_saved {
                    open.save(&file)
                } else {
                    file.clone()
                };
                for edit in taken_back(kind, at, &before) {
                    open.edit(edit);
                }
                let back = open.save(&disk);
                let parts = changed_parts(&disk, &back);
                let now = read(&back);
                let case = format!("{kind} {at}, saved: {is_saved}");
                assert_eq!(now.names, before.names, "{case}");
                assert_eq!(now.tables, before.tables, "{case}");
                // The chart, the notes and the rules did not hear of it.
                if !is_saved {
                    assert!(parts.iter().all(|name| name == SHEET), "{case}: {parts:?}");
                    changed(&file, &back, SHEET, &[]);
                }
            }
        }
    }
}

#[test]
fn an_order_of_calculation_names_no_cell_without_a_formula() {
    let file = rich_book();
    let mut open = Open::<Xlsx>::new(&file);
    open.edit(ops(json!([set("C3", 9)])));
    let same = open.save(&file);
    assert_eq!(changed_parts(&file, &same), [SHEET]);
    open.edit(ops(json!([set("C6", 9)])));
    let without = open.save(&same);
    assert_eq!(changed_parts(&same, &without), [LINKS, ORDER, SHEET]);
}
