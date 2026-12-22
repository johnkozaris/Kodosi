use std::fmt::Write as _;

use package::{Xml, read_piece, xml_of};
use serde_json::Value;
use text::Node;

use super::{
    Out,
    look::{rank, wrapped},
    text_attr,
};
use crate::{
    model::schema,
    read::{is_word, word_attribute, word_child},
};

const NEW_TABLE: &str = concat!(
    r#"<w:tblPr><w:tblW w:w="0" w:type="auto"/><w:tblBorders>"#,
    r#"<w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"<w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/>"#,
    r#"</w:tblBorders></w:tblPr>"#,
);

const CELL_ORDER: &str = "\
    cnfStyle tcW gridSpan hMerge vMerge tcBorders shd noWrap tcMar textDirection tcFitText \
    vAlign hideMark headers cellIns cellDel cellMerge tcPrChange";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Merge {
    Apart,
    Starts,
    Continues,
}

fn merge_of(properties: Xml<'_, '_>) -> Merge {
    match word_child(properties, "vMerge") {
        None => Merge::Apart,
        Some(merge) if word_attribute(merge, "val") == Some("restart") => Merge::Starts,
        Some(_) => Merge::Continues,
    }
}

struct Place {
    start: u64,
    span: u64,
    merged: bool,
}

fn places_of(row: &Node) -> Vec<Place> {
    let mut start = 0;
    row.content()
        .children()
        .iter()
        .map(|cell| {
            let span = cell
                .attrs()
                .get("span")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1);
            let merged = cell.attrs().get("merged").and_then(Value::as_bool) == Some(true);
            let place = Place {
                start,
                span,
                merged,
            };
            start += span;
            place
        })
        .collect()
}

fn grid_of(columns: u64, width: u64) -> String {
    let columns = columns.max(1);
    let mut xml = "<w:tblGrid>".to_owned();
    for _ in 0..columns {
        let _ = write!(xml, r#"<w:gridCol w:w="{}"/>"#, width / columns);
    }
    xml.push_str("</w:tblGrid>");
    xml
}

impl Out<'_> {
    pub(super) fn table(&mut self, node: &Node) -> Result<String, String> {
        let rows = node.content().children();
        let places: Vec<Vec<Place>> = rows.iter().map(places_of).collect();
        let columns = places
            .iter()
            .filter_map(|row| row.last().map(|cell| cell.start + cell.span))
            .max()
            .unwrap_or(1);
        let mut xml = format!("<w:tbl>{}", self.table_props(node, columns)?);
        for (index, row) in rows.iter().enumerate() {
            xml.push_str("<w:tr>");
            if text_attr(row, "props").is_some() {
                xml.push_str(self.piece(row, "props")?);
            }
            let below = places.get(index + 1);
            for (cell, place) in row.content().children().iter().zip(&places[index]) {
                let merge = if place.merged {
                    Merge::Continues
                } else if below.is_some_and(|below| {
                    below
                        .iter()
                        .any(|other| other.start == place.start && other.merged)
                }) {
                    Merge::Starts
                } else {
                    Merge::Apart
                };
                xml.push_str("<w:tc>");
                xml.push_str(&self.cell_props(cell, place.span, merge)?);
                let blocks = cell.content().children();
                for block in blocks {
                    let inner = self.block(block)?;
                    xml.push_str(&inner);
                }
                if blocks
                    .last()
                    .is_some_and(|block| schema().node_name(block.kind()) == "table")
                {
                    xml.push_str("<w:p/>");
                }
                xml.push_str("</w:tc>");
            }
            xml.push_str("</w:tr>");
        }
        xml.push_str("</w:tbl>");
        Ok(xml)
    }

    fn table_props(&self, node: &Node, columns: u64) -> Result<String, String> {
        if text_attr(node, "props").is_none() {
            return Ok(format!("{NEW_TABLE}{}", grid_of(columns, self.text_width)));
        }
        read_piece(self.piece(node, "props")?, &self.namespaces, |pieces| {
            let properties = word_child(pieces, "tblPr").map_or("<w:tblPr/>", xml_of);
            let grid = word_child(pieces, "tblGrid");
            let widths: Vec<u64> = grid.map_or_else(Vec::new, |grid| {
                grid.children()
                    .filter(|column| is_word(*column, "gridCol"))
                    .map(|column| {
                        word_attribute(column, "w")
                            .and_then(|width| width.parse().ok())
                            .unwrap_or(0)
                    })
                    .collect()
            });
            let total: u64 = widths.iter().sum();
            let grid = match grid {
                Some(grid) if widths.len() as u64 == columns => xml_of(grid).to_owned(),
                _ => grid_of(columns, if total > 0 { total } else { self.text_width }),
            };
            format!("{properties}{grid}")
        })
    }

    fn cell_props(&self, cell: &Node, span: u64, merge: Merge) -> Result<String, String> {
        let mut children = Vec::new();
        if text_attr(cell, "props").is_some() {
            let raw = self.piece(cell, "props")?;
            let kept = self.parse_piece(raw, |properties| {
                let now = word_child(properties, "gridSpan")
                    .and_then(|node| word_attribute(node, "val"))
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(1);
                if now == span && merge_of(properties) == merge {
                    return None;
                }
                Some(
                    properties
                        .children()
                        .filter(Xml::is_element)
                        .filter(|child| !is_word(*child, "gridSpan") && !is_word(*child, "vMerge"))
                        .map(|child| {
                            (
                                rank(CELL_ORDER, child.tag_name().name()),
                                xml_of(child).to_owned(),
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            })?;
            match kept {
                Some(kept) => children = kept,
                None => return Ok(raw.to_owned()),
            }
        }
        if span > 1 {
            children.push((
                rank(CELL_ORDER, "gridSpan"),
                format!(r#"<w:gridSpan w:val="{span}"/>"#),
            ));
        }
        let vertical = match merge {
            Merge::Apart => None,
            Merge::Starts => Some(r#"<w:vMerge w:val="restart"/>"#),
            Merge::Continues => Some("<w:vMerge/>"),
        };
        if let Some(vertical) = vertical {
            children.push((rank(CELL_ORDER, "vMerge"), vertical.to_owned()));
        }
        Ok(wrapped("tcPr", children))
    }
}
