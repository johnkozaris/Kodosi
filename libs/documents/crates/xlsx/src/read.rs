use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
};

use document::Unreadable;
use package::{
    Package, Relation, Xml, attributes_but, child, children, escape, relation_id, xml_of,
};
use roxmltree::Document;

use crate::{
    blank,
    calculate::{CALCULATION_TIME, calculated, without_results},
    formats,
    formula::{MOST_COLUMNS, parse_cell, parse_range, translate_shared},
    model::{Cell, DefinedName, Frozen, Kept, Link, Look, Model, Sheet, Value},
    table::Table,
};

pub(crate) const WORKBOOK_PART: &str = "xl/workbook.xml";
pub(crate) const STYLES_PART: &str = "xl/styles.xml";
const STRINGS_PART: &str = "xl/sharedStrings.xml";
const ROW_FACTS: [&str; 5] = ["r", "spans", "ht", "customHeight", "hidden"];
const COLUMN_FACTS: [&str; 6] = ["min", "max", "width", "customWidth", "hidden", "style"];

fn broken(error: impl std::fmt::Display) -> Unreadable {
    Unreadable(error.to_string())
}

/// Some programs, such as those that use the Open XML SDK, put a prefix before the name of every
/// element. What the editor writes has none, so a part that it changes loses its prefix.
pub(crate) fn without_prefix(xml: String) -> String {
    let root = xml
        .split('<')
        .find(|tag| tag.starts_with(|first: char| first.is_alphabetic()));
    let Some((prefix, rest)) = root
        .and_then(|tag| {
            tag.split(['>', '/', ' ', '\t', '\r', '\n'])
                .next()?
                .split_once(':')
        })
        .map(|(prefix, _)| (prefix.to_owned(), root.unwrap_or_default()))
    else {
        return xml;
    };
    // Then the names without a prefix stand for something else.
    if rest.contains(" xmlns=") || xml.contains(&format!(" {prefix}:")) {
        return xml;
    }
    xml.replace(&format!("<{prefix}:"), "<")
        .replace(&format!("</{prefix}:"), "</")
        .replacen(&format!("xmlns:{prefix}="), "xmlns=", 1)
}

pub(crate) fn part_of<'a>(
    sheet: Xml<'_, '_>,
    relations: &'a HashMap<String, Relation>,
) -> Result<&'a str, Unreadable> {
    relation_id(sheet, "id")
        .and_then(|id| relations.get(id))
        .filter(|relation| !relation.external)
        .map(|relation| relation.target.as_str())
        .ok_or_else(|| Unreadable("the workbook has a sheet without a local part".into()))
}

pub(crate) fn read(file: &[u8]) -> Result<Model, Unreadable> {
    let mut package = Package::open(file).map_err(broken)?;
    let workbook_xml = package
        .text(WORKBOOK_PART)
        .ok_or_else(|| Unreadable("the file has no workbook".to_owned()))?;
    let relations = package.relations(WORKBOOK_PART);
    let strings = shared_strings(&mut package)?;
    let workbook = Document::parse(&workbook_xml).map_err(broken)?;
    let list = child(workbook.root_element(), "sheets")
        .ok_or_else(|| Unreadable("the workbook has no sheets".to_owned()))?;
    let (mut sheets, mut tables) = (Vec::new(), Vec::new());
    let mut numbers = BTreeSet::new();
    for entry in children(list, "sheet") {
        let part = part_of(entry, &relations)?;
        let xml = package
            .text(part)
            .map(without_prefix)
            .ok_or_else(|| Unreadable(format!("cannot read sheet {part}")))?;
        let relations_of = package.relations(part);
        let mut sheet = read_sheet(&xml, &strings, &relations_of)?;
        entry
            .attribute("sheetId")
            .unwrap_or_default()
            .clone_into(&mut sheet.id);
        entry
            .attribute("name")
            .unwrap_or_default()
            .clone_into(&mut sheet.name);
        sheet.number = sheet.id.parse().map_err(broken)?;
        if !numbers.insert(sheet.number) {
            return Err(Unreadable("the workbook repeats a sheet number".into()));
        }
        for relation in relations_of.values() {
            if relation.kind.ends_with("/table")
                && let Some(xml) = package.text(&relation.target)
                && let Ok(parsed) = Document::parse(&xml)
            {
                tables.extend(Table::read(parsed.root_element(), &sheet.id));
            }
        }
        sheets.push(sheet);
    }
    let names = child(workbook.root_element(), "definedNames").map_or_else(Vec::new, |names| {
        children(names, "definedName")
            .map(|name| DefinedName {
                name: name.attribute("name").unwrap_or_default().to_owned(),
                sheet_number: name
                    .attribute("localSheetId")
                    .and_then(|place| sheets.get(place.parse::<usize>().ok()?))
                    .map(|sheet| sheet.number),
                text: name.text().unwrap_or_default().to_owned(),
            })
            .collect()
    });
    let last_number = numbers.last().copied().unwrap_or(0);
    let styles = package.text(STYLES_PART);
    let looks = read_looks(styles.as_deref().unwrap_or(blank::STYLES))?;
    let says = |element, attribute| {
        child(workbook.root_element(), element)
            .and_then(|properties| properties.attribute(attribute))
            .is_some_and(|value| matches!(value, "1" | "true"))
    };
    let model = Model {
        sheets,
        looks,
        names,
        tables,
        moves: Vec::new(),
        last_number,
        dates_from_1904: says("workbookPr", "date1904"),
    };
    // Such a file can have a 0 for each result, as XlsxWriter writes it.
    if says("calcPr", "fullCalcOnLoad") {
        return Ok(calculated(&model, CALCULATION_TIME).map_or_else(
            || without_results(&model),
            |calculation| calculation.model.into_owned(),
        ));
    }
    Ok(model)
}

/// A text of the workbook, and how the file has it if its words do not all look the same.
pub(crate) struct Words {
    text: String,
    looks: Option<String>,
}

pub(crate) fn shared_strings(package: &mut Package<'_>) -> Result<Vec<Words>, Unreadable> {
    if !package.has(STRINGS_PART) {
        return Ok(Vec::new());
    }
    let text = package
        .text(STRINGS_PART)
        .map(without_prefix)
        .ok_or_else(|| Unreadable("cannot read the workbook's shared strings".into()))?;
    let parsed = Document::parse(&text).map_err(broken)?;
    Ok(children(parsed.root_element(), "si")
        .map(|item| words_of(item))
        .collect())
}

fn words_of(item: Xml<'_, '_>) -> Words {
    let parts = || item.children().filter(Xml::is_element);
    let looks = parts()
        .any(|part| part.tag_name().name() != "t")
        .then(|| parts().map(xml_of).collect());
    let text = item
        .descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "t")
        .filter(|node| {
            node.parent()
                .is_none_or(|parent| parent.tag_name().name() != "rPh")
        })
        .filter_map(|node| node.text())
        .collect();
    Words { text, looks }
}

pub(crate) fn cell_of(element: Xml<'_, '_>, strings: &[Words]) -> Result<Cell, Unreadable> {
    let kind = element.attribute("t").unwrap_or("n");
    let text = child(element, "v").and_then(|value| value.text());
    let mut kept = Kept {
        attributes: attributes_but(element, &["r", "s", "t"]),
        ..Kept::default()
    };
    if let Some(formula) = child(element, "f")
        && formula.attribute("t") == Some("array")
        && let Some([top, left, bottom, right]) = formula.attribute("ref").and_then(parse_range)
    {
        let attributes = attributes_but(formula, &["ref"]);
        kept.array = Some((attributes, bottom - top, right - left));
    }
    let mut words = |words: &Words| {
        kept.words.clone_from(&words.looks);
        Value::Text(words.text.clone())
    };
    let value = match kind {
        "s" => text
            .and_then(|index| index.parse::<usize>().ok())
            .and_then(|index| strings.get(index))
            .map(&mut words),
        "str" | "d" => text.map(|text| Value::Text(text.to_owned())),
        "inlineStr" => child(element, "is").map(|item| words(&words_of(item))),
        "b" => text.map(|text| Value::Bool(text == "1")),
        "e" => text.map(|text| Value::Error {
            error: text.to_owned(),
        }),
        "n" => text
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|number| number.is_finite())
            .map(Value::Number),
        _ => None,
    };
    if text.is_some() && value.is_none() {
        return Err(Unreadable(
            "the sheet contains an unreadable cell value".into(),
        ));
    }
    Ok(Cell {
        value,
        iso_date: kind == "d" && text.is_some(),
        formula: None,
        style: element.attribute("s").and_then(|style| style.parse().ok()),
        kept: (kept != Kept::default()).then(|| Arc::new(kept)),
    })
}

fn kept_attributes(element: Xml<'_, '_>, read_here: &[&str]) -> String {
    element
        .attributes()
        .filter(|attribute| attribute.namespace().is_none())
        .filter(|attribute| !read_here.contains(&attribute.name()))
        .map(|attribute| format!(r#"{}="{}""#, attribute.name(), escape(attribute.value())))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn is_on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true"))
}

fn column_entries<'a, 'input: 'a>(
    root: Xml<'a, 'input>,
) -> impl Iterator<Item = (std::ops::RangeInclusive<u32>, Xml<'a, 'input>)> {
    child(root, "cols").into_iter().flat_map(|columns| {
        children(columns, "col").filter_map(|column| {
            let number = |name: &str| column.attribute(name)?.parse::<u32>().ok();
            let first = number("min")?.checked_sub(1)?;
            let last = number("max")?.checked_sub(1)?;
            Some((first..=last.min(MOST_COLUMNS - 1), column))
        })
    })
}

pub(crate) fn column_styles_of(root: Xml<'_, '_>) -> BTreeMap<u32, u32> {
    column_entries(root)
        .filter_map(|(lines, column)| {
            let style = column.attribute("style")?.parse::<u32>().ok()?;
            Some(lines.map(move |index| (index, style)))
        })
        .flatten()
        .collect()
}

pub(crate) fn widths_of(root: Xml<'_, '_>) -> BTreeMap<u32, f64> {
    column_entries(root)
        .filter_map(|(lines, column)| {
            let width = column.attribute("width")?.parse::<f64>().ok()?;
            Some(lines.map(move |index| (index, width)))
        })
        .flatten()
        .collect()
}

pub(crate) fn hidden_columns_of(root: Xml<'_, '_>) -> BTreeSet<u32> {
    column_entries(root)
        .filter(|(_, column)| is_on(column.attribute("hidden")))
        .flat_map(|(lines, _)| lines)
        .collect()
}

pub(crate) fn frozen_of(root: Xml<'_, '_>) -> Frozen {
    let Some(view) = child(root, "sheetViews").and_then(|views| child(views, "sheetView")) else {
        return Frozen::default();
    };
    let Some(pane) = child(view, "pane")
        .filter(|pane| matches!(pane.attribute("state"), Some("frozen" | "frozenSplit")))
    else {
        return Frozen::default();
    };
    let lines = |name: &str| {
        pane.attribute(name)
            .and_then(|lines| lines.parse::<u32>().ok())
            .unwrap_or(0)
    };
    let (top, left) = view
        .attribute("topLeftCell")
        .and_then(parse_cell)
        .unwrap_or((0, 0));
    Frozen::new(top, left, lines("ySplit"), lines("xSplit"))
}

pub(crate) fn merges_of(root: Xml<'_, '_>) -> Vec<[u32; 4]> {
    child(root, "mergeCells").map_or_else(Vec::new, |merges| {
        children(merges, "mergeCell")
            .filter_map(|merge| parse_range(merge.attribute("ref")?))
            .collect()
    })
}

fn read_sheet(
    xml: &str,
    strings: &[Words],
    relations: &HashMap<String, Relation>,
) -> Result<Sheet, Unreadable> {
    let parsed = Document::parse(xml).map_err(broken)?;
    let root = parsed.root_element();
    let data = child(root, "sheetData");
    let mut sheet = Sheet {
        chart: data.is_none(),
        ..Sheet::default()
    };
    if let Some(data) = data {
        let mut shared: HashMap<String, (String, u32, u32)> = HashMap::new();
        for row in children(data, "row") {
            if let Some(line) = row
                .attribute("r")
                .and_then(|row| row.parse::<u32>().ok())
                .and_then(|row| row.checked_sub(1))
            {
                if let Some(height) = row.attribute("ht").and_then(|height| height.parse().ok()) {
                    sheet.heights.insert(line, height);
                }
                if is_on(row.attribute("hidden")) {
                    sheet.hidden_rows.insert(line);
                }
                let look = kept_attributes(row, &ROW_FACTS);
                if !look.is_empty() {
                    sheet.row_looks.insert(line, look);
                }
            }
            for element in children(row, "c") {
                let Some((row, column)) = element.attribute("r").and_then(parse_cell) else {
                    continue;
                };
                let mut cell = cell_of(element, strings)?;
                if let Some(formula) = child(element, "f") {
                    cell.formula = formula_of(formula, row, column, &mut shared)
                        .filter(|text| !text.is_empty());
                }
                if !cell.is_empty() {
                    sheet.cells.insert((row, column), cell);
                }
            }
        }
    }
    sheet.merges = merges_of(root);
    sheet.widths = widths_of(root);
    sheet.column_styles = column_styles_of(root);
    sheet.hidden_columns = hidden_columns_of(root);
    sheet.frozen = frozen_of(root);
    for (lines, column) in column_entries(root) {
        let look = kept_attributes(column, &COLUMN_FACTS);
        if !look.is_empty() {
            sheet
                .column_looks
                .extend(lines.map(|index| (index, look.clone())));
        }
    }
    if let Some(links) = child(root, "hyperlinks") {
        sheet.links = children(links, "hyperlink")
            .filter_map(|link| Some((link.attribute("ref")?.to_owned(), link_of(link, relations)?)))
            .collect();
    }
    Ok(sheet)
}

fn link_of(element: Xml<'_, '_>, relations: &HashMap<String, Relation>) -> Option<Link> {
    let relation = relation_id(element, "id").and_then(|id| relations.get(id));
    match (relation, element.attribute("location")) {
        (Some(relation), _) if relation.external => Some(Link::Href(relation.target.clone())),
        (_, Some(location)) if !location.is_empty() => Some(Link::Location(location.to_owned())),
        _ => None,
    }
}

pub(crate) fn formula_of(
    formula: Xml<'_, '_>,
    row: u32,
    column: u32,
    shared: &mut HashMap<String, (String, u32, u32)>,
) -> Option<String> {
    let text = formula.text().map(str::to_owned);
    if formula.attribute("t") != Some("shared") {
        return text;
    }
    let group = formula.attribute("si")?;
    if let Some(text) = text {
        shared.insert(group.to_owned(), (text.clone(), row, column));
        return Some(text);
    }
    let (first, first_row, first_column) = shared.get(group)?;
    Some(translate_shared(
        first,
        i64::from(row) - i64::from(*first_row),
        i64::from(column) - i64::from(*first_column),
    ))
}

fn color_of(color: Option<Xml<'_, '_>>) -> Option<String> {
    color.and_then(|color| color.attribute("rgb")).map(|rgb| {
        rgb.get(rgb.len().saturating_sub(6)..)
            .unwrap_or(rgb)
            .to_owned()
    })
}

fn read_looks(text: &str) -> Result<Vec<Look>, Unreadable> {
    let parsed = Document::parse(text).map_err(broken)?;
    let root = parsed.root_element();
    let fonts: Vec<Xml<'_, '_>> =
        child(root, "fonts").map_or_default(|fonts| children(fonts, "font").collect());
    let fills: Vec<Xml<'_, '_>> =
        child(root, "fills").map_or_default(|fills| children(fills, "fill").collect());
    let number_formats: BTreeMap<&str, &str> = child(root, "numFmts").map_or_default(|formats| {
        children(formats, "numFmt")
            .filter_map(|format| {
                Some((
                    format.attribute("numFmtId")?,
                    format.attribute("formatCode")?,
                ))
            })
            .collect()
    });
    let Some(formats) = child(root, "cellXfs") else {
        return Ok(Vec::new());
    };
    let index_of = |element: Xml<'_, '_>, name: &str| {
        element
            .attribute(name)
            .and_then(|value| value.parse::<usize>().ok())
    };
    Ok(children(formats, "xf")
        .map(|format| {
            let mut look = Look::default();
            if let Some(font) = index_of(format, "fontId").and_then(|index| fonts.get(index)) {
                let on = |name: &str| {
                    child(*font, name).is_some_and(|mark| {
                        !matches!(mark.attribute("val"), Some("0" | "false" | "none"))
                    })
                };
                look.bold = on("b");
                look.italic = on("i");
                look.underline = on("u");
                look.strike = on("strike");
                look.color = color_of(child(*font, "color"));
                look.size = child(*font, "sz")
                    .and_then(|size| size.attribute("val"))
                    .and_then(|size| size.parse().ok());
                look.font = child(*font, "name")
                    .and_then(|name| name.attribute("val"))
                    .map(str::to_owned);
            }
            if let Some(fill) = index_of(format, "fillId").and_then(|index| fills.get(index)) {
                look.fill = child(*fill, "patternFill")
                    .filter(|pattern| pattern.attribute("patternType") == Some("solid"))
                    .and_then(|pattern| color_of(child(pattern, "fgColor")));
            }
            look.number_format = format.attribute("numFmtId").and_then(|id| {
                number_formats
                    .get(id)
                    .copied()
                    .or_else(|| formats::built_in_code(id.parse().ok()?))
                    .map(str::to_owned)
            });
            if let Some(alignment) = child(format, "alignment") {
                look.align = alignment.attribute("horizontal").map(str::to_owned);
                look.vertical = alignment.attribute("vertical").map(str::to_owned);
                look.wrap = alignment.attribute("wrapText") == Some("1");
            }
            look
        })
        .collect())
}
