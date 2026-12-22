use std::fmt::Write as _;

use package::{
    Edit, Edits, Relation, Xml, attributes_but, child, children, escape, spliced, tag_name, xml_of,
};
use roxmltree::Document;

use crate::{
    blank, formats,
    model::{Look, Model},
    read::{STYLES_PART, WORKBOOK_PART, without_prefix},
};

const STYLES_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles";

const STYLES_TYPE: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml";

fn font_xml(look: &Look, (font, size): (&str, f64)) -> String {
    let mut xml = String::from("<font>");
    for (name, on) in [
        ("b", look.bold),
        ("i", look.italic),
        ("strike", look.strike),
        ("u", look.underline),
    ] {
        if on {
            let _ = write!(xml, "<{name}/>");
        }
    }
    let _ = write!(xml, r#"<sz val="{}"/>"#, look.size.unwrap_or(size));
    if let Some(color) = &look.color {
        let _ = write!(xml, r#"<color rgb="FF{}"/>"#, escape(color));
    }
    let name = escape(look.font.as_deref().unwrap_or(font));
    let _ = write!(xml, r#"<name val="{name}"/></font>"#);
    xml
}

struct NumberFormats {
    codes: Vec<(u32, String)>,
    next: u32,
    added: String,
}

impl NumberFormats {
    fn of(root: Xml<'_, '_>) -> Self {
        let codes: Vec<(u32, String)> = child(root, "numFmts").map_or_else(Vec::new, |list| {
            children(list, "numFmt")
                .filter_map(|format| {
                    let id = format.attribute("numFmtId")?.parse().ok()?;
                    Some((id, format.attribute("formatCode")?.to_owned()))
                })
                .collect()
        });
        let next = codes
            .iter()
            .map(|(id, _)| id + 1)
            .max()
            .unwrap_or(formats::FIRST_OWN)
            .max(formats::FIRST_OWN);
        Self {
            codes,
            next,
            added: String::new(),
        }
    }

    fn id(&mut self, code: &str) -> u32 {
        if let Some(id) = formats::built_in_id(code) {
            return id;
        }
        if let Some((id, _)) = self.codes.iter().find(|(_, known)| known == code) {
            return *id;
        }
        let id = self.next;
        self.next += 1;
        let _ = write!(
            self.added,
            r#"<numFmt numFmtId="{id}" formatCode="{}"/>"#,
            escape(code)
        );
        self.codes.push((id, code.to_owned()));
        id
    }
}

fn cell_format_xml(look: &Look, font: usize, fill: usize, format: u32) -> String {
    let mut xml = format!(
        r#"<xf numFmtId="{format}" fontId="{font}" fillId="{fill}" borderId="0" xfId="0" applyFont="1""#
    );
    if look.align.is_none() && look.vertical.is_none() && !look.wrap {
        xml.push_str("/>");
        return xml;
    }
    xml.push_str(r#" applyAlignment="1"><alignment"#);
    if let Some(align) = &look.align {
        let _ = write!(xml, r#" horizontal="{}""#, escape(align));
    }
    if let Some(vertical) = &look.vertical {
        let _ = write!(xml, r#" vertical="{}""#, escape(vertical));
    }
    if look.wrap {
        xml.push_str(r#" wrapText="1""#);
    }
    xml.push_str("/></xf>");
    xml
}

/// The list with more in it. How many it holds may stay unsaid, so the count goes.
fn grown(list: Xml<'_, '_>, added: &str) -> Edit {
    let name = tag_name(list);
    let held: String = list.children().map(xml_of).collect();
    let attributes = attributes_but(list, &["count"]);
    let text = format!("<{name}{attributes}>{held}{added}</{name}>");
    (list.range(), text)
}

pub(super) fn add_looks(model: &Model, package: &mut Edits<'_>) -> Result<(), String> {
    let own = package.package.text(STYLES_PART).map(without_prefix);
    let xml = own.as_deref().unwrap_or(blank::STYLES);
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    let root = parsed.root_element();
    let count =
        |name: &str, item: &str| child(root, name).map_or(0, |list| children(list, item).count());
    let new_looks = &model.looks[count("cellXfs", "xf").min(model.looks.len())..];
    if new_looks.is_empty() {
        return Ok(());
    }
    let mut fonts = count("fonts", "font");
    let mut fills = count("fills", "fill");
    let mut formats = NumberFormats::of(root);
    let mut fonts_added = String::new();
    let mut fills_added = String::new();
    let mut cells_added = String::new();
    let default_font = model.default_font();
    for look in new_looks {
        fonts_added.push_str(&font_xml(look, default_font));
        fonts += 1;
        let fill = look.fill.as_ref().map_or(0, |fill| {
            let _ = write!(
                fills_added,
                r#"<fill><patternFill patternType="solid"><fgColor rgb="FF{}"/></patternFill></fill>"#,
                escape(fill)
            );
            fills += 1;
            fills - 1
        });
        let format = look
            .number_format
            .as_ref()
            .map_or(0, |code| formats.id(code));
        cells_added.push_str(&cell_format_xml(look, fonts - 1, fill, format));
    }
    let mut edits = Vec::new();
    for (name, added) in [
        ("numFmts", formats.added),
        ("fonts", fonts_added),
        ("fills", fills_added),
        ("cellXfs", cells_added),
    ] {
        match child(root, name) {
            _ if added.is_empty() => {}
            Some(list) => edits.push(grown(list, &added)),
            None if name == "numFmts" => {
                let first = root.first_element_child().ok_or("the styles are empty")?;
                let at = first.range().start;
                edits.push((at..at, format!("<numFmts>{added}</numFmts>")));
            }
            None => return Err(format!("the styles have no {name}")),
        }
    }
    let styles = spliced(xml, edits);
    if own.is_some() {
        package.put(STYLES_PART, styles);
        return Ok(());
    }
    // A workbook may come without styles. The first look that someone gives a cell needs them.
    let relations = package.package.relations(WORKBOOK_PART);
    if relations
        .values()
        .any(|relation| relation.kind.ends_with("/styles"))
    {
        return Err("the file keeps its styles somewhere else".to_owned());
    }
    let relation = Relation {
        kind: STYLES_KIND.to_owned(),
        target: STYLES_PART.to_owned(),
        external: false,
    };
    package.relate(WORKBOOK_PART, "rIdStyles", relation);
    package.add(STYLES_PART, styles, STYLES_TYPE);
    Ok(())
}
