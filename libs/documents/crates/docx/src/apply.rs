use std::collections::{BTreeMap, HashSet};

use document::{Assets, Ordered, Refused};
use serde_json::Value;
use text::{Node, Step};

use crate::{
    model::{Change, Model, Source, schema},
    ops::{self, Op},
    writable::{Held, writable_change},
};

fn invalid(error: impl std::fmt::Display) -> Refused {
    Refused::Invalid(error.to_string())
}

pub(crate) fn block_id(node: &Node) -> Option<&str> {
    node.attrs().get("id").and_then(Value::as_str)
}

fn touched_blocks(doc: &Node, from: usize, to: usize) -> Vec<String> {
    let Ok(first) = doc.resolve(from) else {
        return Vec::new();
    };
    let Ok(last) = doc.resolve(to) else {
        return Vec::new();
    };
    (first.index(0)..=last.index(0))
        .filter_map(|index| doc.maybe_child(index))
        .filter_map(block_id)
        .map(str::to_owned)
        .collect()
}

pub(crate) fn run_steps(doc: &Node, steps: &[Value]) -> Result<(Node, Vec<String>), text::Failed> {
    let mut doc = doc.clone();
    let mut touched = HashSet::new();
    for json in steps {
        let step = Step::from_json(schema(), json)?;
        if let Some((from, to)) = step.range() {
            touched.extend(touched_blocks(&doc, from, to));
        }
        doc = step.apply(schema(), &doc)?;
    }
    Ok((doc, touched.into_iter().collect()))
}

pub(crate) fn apply(
    model: &mut Model,
    change: Change,
    since: &[Ordered<Change>],
    assets: &Assets,
) -> Result<Change, Refused> {
    let (steps, keep, sources) = match change {
        Change::Steps {
            steps,
            keep,
            sources,
            ..
        } => {
            let moved = since
                .iter()
                .any(|ordered| matches!(ordered.change, Change::Steps { .. }));
            if moved {
                return Err(Refused::Behind(
                    "The text moved. Move the steps and send them again.".to_owned(),
                ));
            }
            (steps, keep, sources)
        }
        Change::Ops { ops, track, author } => {
            for ordered in since {
                let Change::Steps { touched, .. } = &ordered.change else {
                    continue;
                };
                let conflict = ops
                    .iter()
                    .flat_map(Op::targets)
                    .find(|target| touched.iter().any(|block| block == target));
                if let Some(block) = conflict {
                    return Err(Refused::Behind(format!(
                        "{} changed block {block} after you read it. Read again.",
                        ordered.author
                    )));
                }
            }
            let steps = ops::to_steps(&model.doc, &ops, track.then_some(author.as_str()))
                .map_err(Refused::Invalid)?;
            (steps, BTreeMap::new(), BTreeMap::new())
        }
        Change::Merge { ops, keep, sources } => {
            let steps = ops::to_steps(&model.doc, &ops, None).map_err(Refused::Invalid)?;
            if steps.is_empty() {
                return Ok(Change::Steps {
                    steps,
                    touched: Vec::new(),
                    keep: BTreeMap::new(),
                    sources: BTreeMap::new(),
                });
            }
            (steps, keep, sources)
        }
    };
    let (doc, touched) = run_steps(&model.doc, &steps).map_err(invalid)?;
    let held = Held {
        raws: &model.raws,
        keep: &keep,
        assets,
    };
    writable_change(&model.doc, &doc, &held).map_err(Refused::Invalid)?;
    model.doc = doc;
    model
        .raws
        .extend(keep.iter().map(|(key, value)| (key.clone(), value.clone())));
    if !sources.is_empty() {
        for node in model.doc.content().children() {
            if let Some(id) = block_id(node)
                && let Some(xml) = sources.get(id)
            {
                model.sources.insert(
                    id.to_owned(),
                    Source {
                        node: node.clone(),
                        xml: xml.clone(),
                    },
                );
            }
        }
    }
    Ok(Change::Steps {
        steps,
        touched,
        keep,
        sources,
    })
}
