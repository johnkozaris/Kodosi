use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
};

use serde_json::{Map, Value, json};
use text::{Failed, Fragment, Node, Slice, Step, diff::changed, merge::stretches};

use crate::{
    apply::block_id,
    model::{Change, Model, schema},
    ops::{new_id, paragraph_of},
};

/// What another program wrote in place of the blocks that it had read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    base: Vec<String>,
    hunks: Vec<(Range<usize>, Vec<Block>)>,
    pub(crate) keep: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Block {
    key: String,
    node: Node,
    xml: Option<String>,
}

fn content_key(node: &Node) -> String {
    let mut json = node.to_json(schema());
    if let Some(attrs) = json.get_mut("attrs").and_then(Value::as_object_mut) {
        attrs.remove("id");
    }
    json.to_string()
}

fn keys_of(doc: &Node) -> Vec<String> {
    doc.content().children().iter().map(content_key).collect()
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let (base, keys) = (keys_of(&from.doc), keys_of(&to.doc));
    let mut keep = BTreeMap::new();
    let mut block = |index: usize| {
        let node = to.doc.content().children()[index].clone();
        collect_raws(&node.to_json(schema()), to, &mut keep);
        let source = block_id(&node).and_then(|id| to.sources.get(id));
        Block {
            key: keys[index].clone(),
            xml: source.map(|source| source.xml.clone()),
            node,
        }
    };
    let mut hunks = Vec::new();
    for (old, mut new) in changed(&base, &keys) {
        // One by one, so that a change here meets only the block in its own place.
        for index in old.clone() {
            hunks.push((
                index..index + 1,
                new.next().map(&mut block).into_iter().collect(),
            ));
        }
        if !new.is_empty() {
            hunks.push((old.end..old.end, new.map(&mut block).collect()));
        }
    }
    if hunks.is_empty() {
        return Vec::new();
    }
    vec![Change::Written(Written { base, hunks, keep })]
}

impl Written {
    pub(crate) fn distance(&self) -> usize {
        self.hunks
            .iter()
            .map(|(old, new)| old.len().max(new.len()))
            .sum()
    }

    /// The places in the document as it is now, and what goes there. A block that changed here as well
    /// stays, and what was written for it follows.
    fn edits(&self, now: &[String]) -> Vec<(Range<usize>, Vec<&Block>)> {
        let mut edits = Vec::new();
        for stretch in stretches(changed(&self.base, now), &self.hunks) {
            let mut blocks: Vec<_> = self.hunks[stretch.written]
                .iter()
                .flat_map(|(_, blocks)| blocks)
                .collect();
            let mut at = stretch.now;
            if stretch.both || at.is_empty() {
                let here = &now[stretch.before.start..at.end];
                blocks.retain(|block| !here.contains(&block.key));
                at.start = at.end;
            }
            if !at.is_empty() || !blocks.is_empty() {
                edits.push((at, blocks));
            }
        }
        edits
    }

    /// The steps for the document as it is now, and the bytes of each new block by its id.
    pub(crate) fn steps(
        &self,
        doc: &Node,
    ) -> Result<(Vec<Value>, BTreeMap<String, String>), Failed> {
        let children = doc.content().children();
        let mut edits = self.edits(&keys_of(doc));
        let mut positions = vec![0];
        for node in children {
            positions.push(positions[positions.len() - 1] + node.node_size());
        }
        let gone: HashSet<_> = edits.iter().flat_map(|(at, _)| at.clone()).collect();
        let mut taken: HashSet<_> = (0..children.len())
            .filter(|index| !gone.contains(index))
            .filter_map(|index| block_id(&children[index]).map(str::to_owned))
            .collect();
        let mut left = children.len();
        let mut sources = BTreeMap::new();
        let mut steps = Vec::new();
        while let Some((at, mut blocks)) = edits.pop() {
            left = left + blocks.len() - at.len();
            if left == 0 {
                // The document needs a block at every step.
                blocks = edits.drain(..).flat_map(|(_, blocks)| blocks).collect();
            }
            let mut nodes = Vec::with_capacity(blocks.len());
            for block in blocks {
                // Equal bytes give equal ids, such as those of empty paragraphs.
                let mut id = block_id(&block.node).unwrap_or_default().to_owned();
                if taken.contains(&id) {
                    id = new_id(doc, sources.len());
                }
                nodes.push(with_id(&block.node, &id)?);
                if let Some(xml) = &block.xml {
                    sources.insert(id.clone(), xml.clone());
                }
                taken.insert(id);
            }
            if left == 0 && nodes.is_empty() {
                let empty = paragraph_of("", None, Some(&new_id(doc, 0)), None);
                nodes.push(empty.map_err(Failed)?);
            }
            let step = Step::Replace {
                from: positions[at.start],
                to: positions[at.end],
                slice: Slice::new(Fragment::from_array(nodes), 0, 0),
                structure: false,
            };
            steps.push(step.to_json(schema()));
        }
        Ok((steps, sources))
    }
}

fn with_id(node: &Node, id: &str) -> Result<Node, Failed> {
    if block_id(node) == Some(id) {
        return Ok(node.clone());
    }
    let mut json = node.to_json(schema());
    json["attrs"]["id"] = json!(id);
    Node::from_json(schema(), &json)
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
