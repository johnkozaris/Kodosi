use std::collections::HashMap;

use package::{
    Edit, Edits, RELATIONSHIPS, Relation, Xml, appended, child, children, escape, relation_id,
    spliced, xml_of,
};
use roxmltree::Document;

use super::{new_sheet_xml, place_before, set_attribute};
use crate::{
    formula::parse_cell,
    model::{Model, Sheet},
    read::{WORKBOOK_PART, part_of, without_prefix},
};

const SHEET_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";

const SHEET_TYPE: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";

const AFTER_CALCULATION: &str = "\
    oleSize customWorkbookViews pivotCaches smartTagPr smartTagTypes webPublishing \
    fileRecoveryPr webPublishObjects extLst";

/// The entry of a tab with this name, and otherwise as the file spells it.
fn named_entry(entry: Xml<'_, '_>, name: &str) -> String {
    let xml = xml_of(entry);
    let stated = entry.attribute_node("name");
    let Some(stated) = stated.filter(|stated| stated.value() != name) else {
        return xml.to_owned();
    };
    let start = entry.range().start;
    let value = stated.range_value();
    format!(
        "{}{}{}",
        &xml[..value.start - start],
        escape(name).replace('\'', "&apos;"),
        &xml[value.end - start..]
    )
}

fn add_sheet(sheet: &Sheet, package: &mut Edits<'_>) -> Result<String, String> {
    let number = sheet.number;
    let part = format!("xl/worksheets/sheetN{number}.xml");
    let id = format!("rIdSheet{number}");
    package.add(&part, new_sheet_xml(sheet)?, SHEET_TYPE);
    let relation = Relation {
        kind: SHEET_KIND.to_owned(),
        target: part,
        external: false,
    };
    package.relate(WORKBOOK_PART, &id, relation);
    Ok(format!(
        r#"<sheet xmlns:r="{RELATIONSHIPS}" name="{}" sheetId="{number}" r:id="{id}"/>"#,
        escape(&sheet.name)
    ))
}

pub(super) fn workbook_edits(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let xml = without_prefix(package.text(WORKBOOK_PART)?);
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let known: Vec<(u32, Xml<'_, '_>)> = children(list, "sheet")
        .filter_map(|entry| Some((entry.attribute("sheetId")?.parse().ok()?, entry)))
        .collect();
    let mut edits = name_edits(
        model,
        parsed.root_element(),
        known.iter().map(|(number, _)| *number),
    );
    let stated = known
        .iter()
        .map(|(number, entry)| (*number, entry.attribute("name").unwrap_or_default()));
    let wanted = model
        .sheets
        .iter()
        .map(|sheet| (sheet.number, sheet.name.as_str()));
    if !stated.eq(wanted) {
        let relations = package.package.relations(WORKBOOK_PART);
        for (number, entry) in &known {
            if model.sheets.iter().all(|sheet| sheet.number != *number)
                && let Some(id) = relation_id(*entry, "id")
            {
                package.unrelate(WORKBOOK_PART, id);
                if let Some(relation) = relations.get(id) {
                    package.remove(&relation.target);
                }
            }
        }
        let mut entries = String::new();
        for sheet in &model.sheets {
            let entry = known.iter().find(|(number, _)| *number == sheet.number);
            entries.push_str(&match entry {
                Some((_, entry)) => named_entry(*entry, &sheet.name),
                None => add_sheet(sheet, package)?,
            });
        }
        edits.push(match (known.first(), known.last()) {
            (Some((_, first)), Some((_, last))) => (first.range().start..last.range().end, entries),
            _ => appended(list, entries),
        });
    }
    if !edits.is_empty() {
        package.put(WORKBOOK_PART, spliced(&xml, edits));
    }
    Ok(())
}

fn name_edits(model: &Model, root: Xml<'_, '_>, original: impl Iterator<Item = u32>) -> Vec<Edit> {
    let Some(names) = child(root, "definedNames") else {
        return Vec::new();
    };
    let original: Vec<_> = original.collect();
    let positions: HashMap<_, _> = model
        .sheets
        .iter()
        .enumerate()
        .map(|(index, sheet)| (sheet.number, index))
        .collect();
    let definitions: HashMap<_, _> = model
        .names
        .iter()
        .map(|name| ((name.sheet_number, name.name.as_str()), &name.text))
        .collect();
    let mut edits = Vec::new();
    for name in children(names, "definedName") {
        let scope = if let Some(attr) = name.attribute_node("localSheetId") {
            let Some(&number) = attr
                .value()
                .parse::<usize>()
                .ok()
                .and_then(|i| original.get(i))
            else {
                continue;
            };
            let Some(index) = positions.get(&number) else {
                edits.push((name.range(), String::new()));
                continue;
            };
            if attr.value() != index.to_string() {
                edits.push((attr.range_value(), index.to_string()));
            }
            Some(number)
        } else {
            None
        };
        let key = (scope, name.attribute("name").unwrap_or_default());
        if let Some(&text) = definitions.get(&key)
            && name.text().unwrap_or_default() != text
            && let Some(node) = name.first_child().filter(Xml::is_text)
        {
            edits.push((node.range(), escape(text)));
        }
    }
    edits
}

/// A sheet as the file has it. Another program can name the parts anew when it saves.
pub(super) struct Tab {
    pub(super) number: u32,
    pub(super) name: String,
    pub(super) part: String,
}

pub(super) fn tabs_of(package: &mut Edits<'_>) -> Result<Vec<Tab>, String> {
    let xml = without_prefix(package.text(WORKBOOK_PART)?);
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let relations = package.package.relations(WORKBOOK_PART);
    children(list, "sheet")
        .filter_map(|sheet| {
            let number = sheet.attribute("sheetId")?.parse().ok()?;
            let name = sheet.attribute("name").unwrap_or_default().to_owned();
            let part = part_of(sheet, &relations).map_err(|error| error.0);
            Some(part.map(|part| Tab {
                number,
                name,
                part: part.to_owned(),
            }))
        })
        .collect()
}

/// Excel takes a file for damaged if its order of calculation names a cell without a formula. It makes
/// a new one for a file that has none.
pub(super) fn calculation_order_edit(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let relations = package.package.relations(WORKBOOK_PART);
    let mut chains = relations.iter();
    let Some((id, chain)) = chains.find(|(_, relation)| relation.kind.ends_with("/calcChain"))
    else {
        return Ok(());
    };
    let xml = package.text(&chain.target)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let mut number = 0;
    let mut cells = parsed.root_element().children().filter(Xml::is_element);
    let is_stale = cells.any(|cell| {
        // A cell without the number of its sheet is on the one of the cell before it.
        if let Some(sheet) = cell.attribute("i").and_then(|sheet| sheet.parse().ok()) {
            number = sheet;
        }
        let sheet = model.sheets.iter().find(|sheet| sheet.number == number);
        let place = cell.attribute("r").and_then(parse_cell);
        let found = place.and_then(|place| sheet?.cells.get(&place));
        found.is_none_or(|cell| cell.formula.is_none())
    });
    if is_stale {
        package.unrelate(WORKBOOK_PART, id);
        package.remove(&chain.target);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Recalculation {
    Asked,
    NotAsked,
    AsTheFileHasIt,
}

pub(super) fn recalculation_edit(
    package: &mut Edits<'_>,
    recalculation: Recalculation,
) -> Result<(), String> {
    let asked = match recalculation {
        Recalculation::Asked => true,
        Recalculation::NotAsked => false,
        Recalculation::AsTheFileHasIt => return Ok(()),
    };
    let xml = without_prefix(package.text(WORKBOOK_PART)?);
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let properties = child(root, "calcPr");
    let request = properties.and_then(|properties| properties.attribute_node("fullCalcOnLoad"));
    if request.is_some_and(|request| matches!(request.value(), "1" | "true")) == asked {
        return Ok(());
    }
    let edit = match (properties, request) {
        (Some(properties), _) if asked => set_attribute(properties, "fullCalcOnLoad", "1"),
        (Some(properties), Some(_)) if properties.attributes().len() == 1 => {
            (properties.range(), String::new())
        }
        (Some(_), Some(request)) => {
            let start = xml[..request.range().start].trim_end().len();
            (start..request.range().end, String::new())
        }
        _ => {
            let at = place_before(root, AFTER_CALCULATION);
            (at..at, r#"<calcPr fullCalcOnLoad="1"/>"#.to_owned())
        }
    };
    package.put(WORKBOOK_PART, spliced(&xml, vec![edit]));
    Ok(())
}
