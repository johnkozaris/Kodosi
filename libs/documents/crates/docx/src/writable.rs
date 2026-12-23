use std::collections::HashMap;

use document::Assets;
use package::Pieces;
use serde_json::Value;
use text::Node;

use crate::{apply::block_id, model::schema, write::new_picture};

pub(crate) const MOST_SPAN: u64 = 1000;

pub(crate) fn writable_change(
    before: &Node,
    after: &Node,
    pieces: &Pieces,
    assets: &Assets,
) -> Result<(), String> {
    let kept: HashMap<&str, &Node> = before
        .content()
        .children()
        .iter()
        .filter_map(|block| Some((block_id(block)?, block)))
        .collect();
    for block in after.content().children() {
        let unchanged = block_id(block)
            .and_then(|id| kept.get(id))
            .is_some_and(|old| *old == block);
        if !unchanged {
            writable(block, pieces, assets)?;
        }
    }
    Ok(())
}

fn writable(node: &Node, pieces: &Pieces, assets: &Assets) -> Result<(), String> {
    let attrs = node.attrs();
    let name = schema().node_name(node.kind());
    match name {
        "paragraph" | "table" | "tableRow" => pieces.check_if_named(name, attrs.get("props"))?,
        "tableCell" => {
            pieces.check_if_named(name, attrs.get("props"))?;
            let span = attrs.get("span").and_then(Value::as_u64);
            if span.is_some_and(|span| span > MOST_SPAN) {
                return Err(format!("A table cell spans at most {MOST_SPAN} columns."));
            }
        }
        "opaque" | "inlineOpaque" => pieces.check(name, attrs.get("raw"))?,
        "image" => match attrs.get("raw") {
            None | Some(Value::Null) => {
                let asset = attrs.get("asset").and_then(Value::as_str);
                if asset.and_then(|asset| new_picture(assets, asset)).is_none() {
                    return Err(
                        "A new picture needs a PNG, JPEG or GIF that the document holds."
                            .to_owned(),
                    );
                }
            }
            raw => pieces.check(name, raw)?,
        },
        _ => {}
    }
    for mark in node.marks() {
        match schema().mark_name(mark.kind()) {
            "run" => pieces.check_if_named("run", mark.attrs().get("props"))?,
            "link" if mark.text_attr("href").is_none() => {
                return Err("A link needs an address.".to_owned());
            }
            "link" => pieces.check_if_named("link", mark.attrs().get("raw"))?,
            _ => {}
        }
    }
    for child in node.content().children() {
        writable(child, pieces, assets)?;
    }
    Ok(())
}
