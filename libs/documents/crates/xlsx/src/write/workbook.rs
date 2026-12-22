use std::collections::HashMap;

use package::{
    Edit, Edits, RELATIONSHIPS, Relation, Xml, appended, child, children, escape, relation_id,
    spliced, tag_name, xml_of,
};
use roxmltree::Document;

use super::{new_sheet_xml, place_before};
use crate::{
    model::{Model, Sheet},
    read::{WORKBOOK_PART, part_of},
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

fn add_sheet(sheet: &Sheet, prefix: &str, package: &mut Edits<'_>) -> Result<String, String> {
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
        r#"<{prefix}sheet xmlns:r="{RELATIONSHIPS}" name="{}" sheetId="{number}" r:id="{id}"/>"#,
        escape(&sheet.name)
    ))
}

pub(super) fn workbook_edits(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let xml = package.text(WORKBOOK_PART)?;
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
        let prefix = tag_name(list).trim_end_matches("sheets");
        let mut entries = String::new();
        for sheet in &model.sheets {
            let entry = known.iter().find(|(number, _)| *number == sheet.number);
            entries.push_str(&match entry {
                Some((_, entry)) => named_entry(*entry, &sheet.name),
                None => add_sheet(sheet, prefix, package)?,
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

/// The part of each sheet by its number. Another program can name the parts anew when it saves.
pub(super) fn sheet_parts(package: &mut Edits<'_>) -> Result<HashMap<u32, String>, String> {
    let xml = package.text(WORKBOOK_PART)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sheets").ok_or("the workbook has no sheets")?;
    let relations = package.package.relations(WORKBOOK_PART);
    children(list, "sheet")
        .filter_map(|sheet| {
            let number = sheet.attribute("sheetId")?.parse().ok()?;
            let part = part_of(sheet, &relations).map_err(|error| error.0);
            Some(part.map(|part| (number, part.to_owned())))
        })
        .collect()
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
    let xml = package.text(WORKBOOK_PART)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let properties = child(root, "calcPr");
    let request = properties.and_then(|properties| {
        properties.attributes().find(|attribute| {
            attribute.namespace().is_none() && attribute.name() == "fullCalcOnLoad"
        })
    });
    if request.is_some_and(|request| matches!(request.value(), "1" | "true")) == asked {
        return Ok(());
    }
    let edit = match (properties, request) {
        (Some(_), Some(request)) if asked => (request.range_value(), "1".to_owned()),
        (Some(properties), Some(_)) if properties.attributes().len() == 1 => {
            (properties.range(), String::new())
        }
        (Some(_), Some(request)) => {
            let start = xml[..request.range().start].trim_end().len();
            (start..request.range().end, String::new())
        }
        (Some(properties), None) => {
            let at = properties.range().start + 1 + tag_name(properties).len();
            (at..at, r#" fullCalcOnLoad="1""#.to_owned())
        }
        (None, _) => {
            let at = place_before(root, AFTER_CALCULATION);
            (at..at, r#"<calcPr fullCalcOnLoad="1"/>"#.to_owned())
        }
    };
    package.put(WORKBOOK_PART, spliced(&xml, vec![edit]));
    Ok(())
}
