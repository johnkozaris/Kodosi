use std::collections::BTreeMap;

use serde_json::{Map, Value};
use text::Node;

use crate::{
    apply::block_id,
    model::{Change, Model, schema},
    ops::Op,
};

const MOST_COMPARED: usize = 2_000_000;

fn content_key(node: &Node) -> String {
    let mut json = node.to_json(schema());
    if let Some(attrs) = json.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("id");
    }
    json.to_string()
}

fn common_blocks(from: &[String], to: &[String]) -> Vec<(usize, usize)> {
    let mut start = 0;
    while start < from.len() && start < to.len() && from[start] == to[start] {
        start += 1;
    }
    let mut tail = 0;
    while from.len() - tail > start
        && to.len() - tail > start
        && from[from.len() - tail - 1] == to[to.len() - tail - 1]
    {
        tail += 1;
    }
    let (from_end, to_end) = (from.len() - tail, to.len() - tail);
    let mut pairs = Vec::from_fn(start, |index| (index, index));
    let (rows, columns) = (from_end - start, to_end - start);
    if rows.saturating_mul(columns) <= MOST_COMPARED && rows > 0 && columns > 0 {
        let mut table = vec![vec![0_u32; columns + 1]; rows + 1];
        for row in (0..rows).rev() {
            for column in (0..columns).rev() {
                table[row][column] = if from[start + row] == to[start + column] {
                    table[row + 1][column + 1] + 1
                } else {
                    table[row + 1][column].max(table[row][column + 1])
                };
            }
        }
        let (mut row, mut column) = (0, 0);
        while row < rows && column < columns {
            if from[start + row] == to[start + column] {
                pairs.push((start + row, start + column));
                row += 1;
                column += 1;
            } else if table[row + 1][column] >= table[row][column + 1] {
                row += 1;
            } else {
                column += 1;
            }
        }
    }
    pairs.extend((0..tail).map(|offset| (from_end + offset, to_end + offset)));
    pairs
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let keys = |model: &Model| -> Vec<String> {
        model
            .doc
            .content()
            .children()
            .iter()
            .map(content_key)
            .collect()
    };
    let (from_keys, to_keys) = (keys(from), keys(to));
    if from_keys == to_keys {
        return Vec::new();
    }
    let kept = common_blocks(&from_keys, &to_keys);
    let from_blocks = from.doc.content().children();
    let to_blocks = to.doc.content().children();
    let mut ops = Vec::new();
    let mut keep = BTreeMap::new();
    let mut sources = BTreeMap::new();
    let mut add_piece = |node: &Node, ops_node: Value| {
        collect_raws(&ops_node, to, &mut keep);
        if let Some(id) = block_id(node)
            && let Some(source) = to.sources.get(id)
        {
            sources.insert(id.to_owned(), source.xml.clone());
        }
        ops_node
    };
    let (mut from_at, mut to_at) = (0_usize, 0_usize);
    for (from_kept, to_kept) in kept
        .iter()
        .copied()
        .chain([(from_blocks.len(), to_blocks.len())])
    {
        let mut anchor = from_at
            .checked_sub(1)
            .and_then(|index| from_blocks.get(index))
            .and_then(block_id)
            .map(str::to_owned);
        while from_at < from_kept && to_at < to_kept {
            let node = &to_blocks[to_at];
            let id = block_id(&from_blocks[from_at])
                .unwrap_or_default()
                .to_owned();
            anchor = block_id(node).map(str::to_owned);
            ops.push(Op::ReplaceBlock {
                block: id,
                node: add_piece(node, node.to_json(schema())),
            });
            from_at += 1;
            to_at += 1;
        }
        while from_at < from_kept {
            ops.push(Op::DeleteBlock {
                block: block_id(&from_blocks[from_at])
                    .unwrap_or_default()
                    .to_owned(),
            });
            from_at += 1;
        }
        while to_at < to_kept {
            let node = &to_blocks[to_at];
            ops.push(Op::InsertBlock {
                after: anchor.clone(),
                node: add_piece(node, node.to_json(schema())),
            });
            anchor = block_id(node).map(str::to_owned);
            to_at += 1;
        }
        from_at = from_kept + 1;
        to_at = to_kept + 1;
    }
    vec![Change::Merge { ops, keep, sources }]
}

fn collect_raws(json: &Value, model: &Model, keep: &mut BTreeMap<String, String>) {
    match json {
        Value::Object(fields) => {
            add_raws(fields, model, keep);
            for value in fields.values() {
                collect_raws(value, model, keep);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_raws(value, model, keep);
            }
        }
        _ => {}
    }
}

fn add_raws(fields: &Map<String, Value>, model: &Model, keep: &mut BTreeMap<String, String>) {
    for name in ["props", "raw"] {
        if let Some(raw) = fields.get(name).and_then(Value::as_str)
            && let Some(xml) = model.raws.get(raw)
        {
            keep.insert(raw.to_owned(), xml.clone());
        }
    }
}
