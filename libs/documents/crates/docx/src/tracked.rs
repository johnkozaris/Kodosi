use serde_json::{Value, json};
use text::{Failed, Mark, Node, Step, StepMap};

use crate::{model::schema, ops::block_start};

const ENDS: [&str; 2] = ["inserted", "deleted"];

pub(crate) fn by(author: &str) -> Value {
    json!({ "author": author, "date": "" })
}

pub(crate) fn mark(name: &str, by: &Value) -> Result<Mark, Failed> {
    Mark::named(schema(), name, Some(by))
}

fn is_change(mark: &Mark) -> bool {
    matches!(schema().mark_name(mark.kind()), "insertion" | "deletion")
}

fn has_change(node: &Node, name: &str) -> bool {
    node.attrs().get(name).is_some_and(|value| !value.is_null())
}

pub(crate) fn is_paragraph(node: &Node) -> bool {
    schema().node_name(node.kind()) == "paragraph"
}

fn is_opaque(node: &Node) -> bool {
    schema().node_name(node.kind()) == "inlineOpaque"
}

pub(crate) fn count(node: &Node) -> usize {
    let own = node.marks().iter().filter(|mark| is_change(mark)).count()
        + ENDS.iter().filter(|name| has_change(node, name)).count();
    own + node.content().children().iter().map(count).sum::<usize>()
}

fn word_deletions(node: &Node, offset: usize, by: &Value) -> Result<Vec<Step>, Failed> {
    let deletion = mark("deletion", by)?;
    let mut steps = Vec::new();
    let mut position = offset;
    for child in node.content().children() {
        let end = position + child.node_size();
        if schema().mark_in("deletion", child.marks()).is_none() && !is_opaque(child) {
            steps.push(Step::AddMark {
                from: position,
                to: end,
                mark: deletion.clone(),
            });
        }
        position = end;
    }
    Ok(steps)
}

fn end_deletion(pos: usize, block: &Node, by: &Value) -> Option<Step> {
    (!has_change(block, "deleted")).then(|| Step::Attr {
        pos,
        attr: "deleted".to_owned(),
        value: by.clone(),
    })
}

pub(crate) fn delete_paragraph(start: usize, node: &Node, by: &Value) -> Result<Vec<Step>, Failed> {
    let mut steps = word_deletions(node, start + 1, by)?;
    steps.extend(end_deletion(start, node, by));
    Ok(steps)
}

pub(crate) fn replace_cell(
    position: usize,
    cell: &Node,
    text: &str,
    by: &Value,
) -> Result<Vec<Step>, Failed> {
    let blocks = cell.content().children();
    let mut steps = Vec::new();
    let mut start = position + 1;
    for (index, block) in blocks.iter().enumerate() {
        steps.extend(word_deletions(block, start + 1, by)?);
        if index + 1 < blocks.len() {
            steps.extend(end_deletion(start, block, by));
        }
        start += block.node_size();
    }
    if !text.is_empty() {
        let new = Node::text(schema(), text, vec![mark("insertion", by)?])?;
        steps.push(Step::replace(start - 1, start - 1, vec![new]));
    }
    Ok(steps)
}

#[derive(Default)]
struct Changes {
    words: Vec<(usize, usize, Mark)>,
    ends: Vec<(usize, &'static str)>,
}

impl Changes {
    fn add_ends(&mut self, node: &Node, position: usize) {
        let ends = ENDS.into_iter().filter(|name| has_change(node, name));
        self.ends.extend(ends.map(|name| (position, name)));
    }

    fn add_under(&mut self, node: &Node, offset: usize) {
        let mut position = offset;
        for child in node.content().children() {
            let end = position + child.node_size();
            if child.is_leaf() {
                let marks = child.marks().iter().filter(|mark| is_change(mark));
                self.words
                    .extend(marks.map(|mark| (position, end, mark.clone())));
            } else {
                self.add_ends(child, position);
                self.add_under(child, position + 1);
            }
            position = end;
        }
    }
}

/// Accepts or rejects the tracked changes of a block, or of all of them.
pub(crate) fn decide(doc: &Node, block: Option<&str>, accept: bool) -> Result<Vec<Step>, Failed> {
    let mut changes = Changes::default();
    match block {
        Some(block) => {
            let (start, node) = block_start(doc, block)?;
            changes.add_ends(node, start);
            changes.add_under(node, start + 1);
        }
        None => changes.add_under(doc, 0),
    }
    if changes.words.is_empty() && changes.ends.is_empty() {
        return Err(Failed("There are no tracked changes there.".to_owned()));
    }
    let stays = |name: &str| matches!(name, "insertion" | "inserted") == accept;
    let mut steps = Vec::new();
    let mut gone = Vec::new();
    for (from, to, mark) in changes.words {
        if stays(schema().mark_name(mark.kind())) {
            steps.push(Step::RemoveMark { from, to, mark });
        } else {
            gone.push((from, to));
        }
    }
    steps.extend(
        changes
            .ends
            .iter()
            .filter(|(_, name)| stays(name))
            .map(|(pos, name)| end_kept(*pos, name)),
    );
    gone.dedup();
    let removals = gone.into_iter().rev();
    steps.extend(removals.map(|(from, to)| Step::replace(from, to, Vec::new())));
    let maps: Vec<StepMap> = steps.iter().map(Step::map).collect();
    let mut current = doc.clone();
    for step in &steps {
        current = step.apply(schema(), &current)?;
    }
    for (pos, name) in changes.ends.into_iter().rev() {
        if stays(name) {
            continue;
        }
        let at = maps.iter().fold(pos, |pos, map| map.map(pos, 1));
        for step in end_removal(&current, at, name)? {
            current = step.apply(schema(), &current)?;
            steps.push(step);
        }
    }
    Ok(steps)
}

fn end_kept(pos: usize, name: &str) -> Step {
    Step::Attr {
        pos,
        attr: name.to_owned(),
        value: Value::Null,
    }
}

/// A paragraph whose end goes joins the next one, or goes with its end when it holds no words.
fn end_removal(doc: &Node, at: usize, name: &str) -> Result<Vec<Step>, Failed> {
    let node = doc
        .node_at(at)?
        .ok_or_else(|| Failed(format!("There is no paragraph at {at}.")))?;
    let end = at + node.node_size();
    let alone = doc.resolve(at)?.parent().child_count() == 1;
    let next = doc.resolve(end)?.node_after()?;
    let children = node.content().children();
    let words = children.iter().any(|child| !is_opaque(child));
    let removed = Step::replace(at, end, Vec::new());
    if !words && !alone {
        return Ok(vec![removed]);
    }
    if words && next.as_ref().is_some_and(is_paragraph) {
        let joined = Step::replace(at + 1, at + 1, children.to_vec());
        return Ok(vec![removed, joined]);
    }
    Ok(vec![end_kept(at, name)])
}
