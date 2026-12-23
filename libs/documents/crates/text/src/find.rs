use crate::{Failed, Node, Schema, Step};

/// Where a text stands in what a node holds from this position on. It can run on in another look, but
/// not over a picture or the end of a paragraph.
pub fn places_of(node: &Node, start: usize, find: &str) -> Vec<(usize, usize)> {
    let find: Vec<u16> = find.encode_utf16().collect();
    let mut places = Vec::new();
    if find.is_empty() {
        return places;
    }
    let mut stretches = Vec::new();
    collect(node, start, &mut stretches);
    for (start, units) in stretches {
        let mut at = 0;
        while let Some(found) = units[at..]
            .windows(find.len())
            .position(|part| part == find)
        {
            let from = start + at + found;
            places.push((from, from + find.len()));
            at += found + find.len();
        }
    }
    places
}

fn collect(node: &Node, start: usize, stretches: &mut Vec<(usize, Vec<u16>)>) {
    let mut position = start;
    let mut runs_on = false;
    for child in node.content().children() {
        match (child.units(), stretches.last_mut()) {
            (Some(units), Some((_, stretch))) if runs_on => stretch.extend(units),
            (Some(units), _) => stretches.push((position, units.to_vec())),
            (None, _) => collect(child, position + 1, stretches),
        }
        runs_on = child.is_text();
        position += child.node_size();
    }
}

impl Step {
    /// Puts a text in place of another one, in the look that the other one starts with.
    pub fn reword(
        schema: &Schema,
        doc: &Node,
        (from, to): (usize, usize),
        with: &str,
    ) -> Result<Self, Failed> {
        let mut nodes = Vec::new();
        if !with.is_empty() {
            let marks = doc
                .node_at(from)?
                .map_or_default(|node| node.marks().to_vec());
            nodes.push(Node::text(schema, with, marks)?);
        }
        Ok(Self::replace(from, to, nodes))
    }
}
