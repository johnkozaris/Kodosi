use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use text::{Failed, Mark, Node, Step, places_of};

use crate::{
    apply::block_id,
    model::{Model, Query, schema},
    tracked::{self, is_paragraph},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    ReplaceText {
        find: String,
        with: String,
        #[serde(default)]
        block: Option<String>,
        #[serde(default)]
        all: bool,
    },
    InsertParagraph {
        text: String,
        #[serde(default)]
        after: Option<String>,
        #[serde(default)]
        style: Option<String>,
    },
    DeleteBlock {
        block: String,
    },
    SetStyle {
        block: String,
        #[serde(default)]
        style: Option<String>,
    },
    FormatText {
        find: String,
        #[serde(default)]
        block: Option<String>,
        #[serde(default)]
        bold: bool,
        #[serde(default)]
        italic: bool,
        #[serde(default)]
        underline: bool,
        #[serde(default)]
        color: Option<String>,
    },
    InsertTable {
        rows: Vec<Vec<String>>,
        #[serde(default)]
        after: Option<String>,
    },
    SetCell {
        table: String,
        row: usize,
        column: usize,
        text: String,
    },
    AcceptChanges {
        #[serde(default)]
        block: Option<String>,
    },
    RejectChanges {
        #[serde(default)]
        block: Option<String>,
    },
}

impl Op {
    pub(crate) fn target(&self) -> Option<&str> {
        match self {
            Self::ReplaceText { block, .. }
            | Self::FormatText { block, .. }
            | Self::AcceptChanges { block }
            | Self::RejectChanges { block } => block.as_deref(),
            Self::InsertParagraph { after, .. } | Self::InsertTable { after, .. } => {
                after.as_deref()
            }
            Self::DeleteBlock { block } | Self::SetStyle { block, .. } => Some(block),
            Self::SetCell { table, .. } => Some(table),
        }
    }
}

pub(crate) fn paragraph_of(
    text: &str,
    style: Option<&str>,
    id: Option<&str>,
    by: Option<&Value>,
) -> Result<Node, Failed> {
    let mut content = Vec::new();
    if !text.is_empty() {
        let marks = by.map(|by| tracked::mark("insertion", by)).transpose()?;
        content.push(Node::text(schema(), text, marks.into_iter().collect())?);
    }
    let attrs = json!({ "style": style, "id": id, "inserted": by });
    Node::named(schema(), "paragraph", Some(&attrs), content)
}

fn table_of(rows: &[Vec<String>], id: &str) -> Result<Node, Failed> {
    let node = |name, content| Node::named(schema(), name, None, content);
    let cell = |text: &String| node("tableCell", vec![paragraph_of(text, None, None, None)?]);
    let rows = rows
        .iter()
        .map(|row| node("tableRow", row.iter().map(cell).collect::<Result<_, _>>()?))
        .collect::<Result<_, _>>()?;
    Node::named(schema(), "table", Some(&json!({ "id": id })), rows)
}

pub(crate) fn block_start<'d>(doc: &'d Node, block: &str) -> Result<(usize, &'d Node), Failed> {
    let mut position = 0;
    for child in doc.content().children() {
        if block_id(child) == Some(block) {
            return Ok((position, child));
        }
        position += child.node_size();
    }
    Err(Failed(format!("There is no block {block}.")))
}

fn end_after(doc: &Node, after: Option<&str>) -> Result<usize, Failed> {
    let Some(after) = after else {
        return Ok(doc.content().size());
    };
    let (start, node) = block_start(doc, after)?;
    Ok(start + node.node_size())
}

pub(crate) fn new_id(doc: &Node, taken: usize) -> String {
    let highest = doc
        .content()
        .children()
        .iter()
        .filter_map(|child| block_id(child)?.strip_prefix("new-")?.parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    format!("new-{}", highest + taken + 1)
}

fn find_places(doc: &Node, block: Option<&str>, find: &str) -> Result<Vec<(usize, usize)>, Failed> {
    if find.is_empty() {
        return Err(Failed("The text to find is empty.".to_owned()));
    }
    let places = match block {
        Some(block) => {
            let (start, node) = block_start(doc, block)?;
            places_of(node, start + 1, find)
        }
        None => places_of(doc, 0, find),
    };
    if places.is_empty() {
        return Err(Failed(format!("The text \"{find}\" is not there.")));
    }
    Ok(places)
}

fn replace_text(
    doc: &Node,
    (from, to): (usize, usize),
    with: &str,
    by: Option<&Value>,
) -> Result<Vec<Step>, Failed> {
    let Some(by) = by else {
        return Ok(vec![Step::reword(schema(), doc, (from, to), with)?]);
    };
    let mut steps = vec![Step::AddMark {
        from,
        to,
        mark: tracked::mark("deletion", by)?,
    }];
    if !with.is_empty() {
        let old = doc.node_at(from)?;
        let mut marks = old.map_or_default(|node| node.marks().to_vec());
        marks.push(tracked::mark("insertion", by)?);
        steps.push(Step::replace(
            to,
            to,
            vec![Node::text(schema(), with, marks)?],
        ));
    }
    Ok(steps)
}

fn format_marks(
    bold: bool,
    italic: bool,
    underline: bool,
    color: Option<&str>,
) -> Result<Vec<Mark>, Failed> {
    let mut marks = Vec::new();
    for (on, name) in [(bold, "bold"), (italic, "italic"), (underline, "underline")] {
        if on {
            marks.push(Mark::named(schema(), name, None)?);
        }
    }
    if let Some(color) = color {
        let look = json!({ "color": color });
        marks.push(Mark::named(schema(), "textStyle", Some(&look))?);
    }
    Ok(marks)
}

fn cell_position<'d>(
    doc: &'d Node,
    table: &str,
    row: usize,
    column: usize,
) -> Result<(usize, &'d Node), Failed> {
    let (start, node) = block_start(doc, table)?;
    let child = |node: &'d Node, index: usize, name: &str| {
        let before = node.content().children().iter().take(index);
        node.maybe_child(index)
            .map(|child| (1 + before.map(Node::node_size).sum::<usize>(), child))
            .ok_or_else(|| Failed(format!("There is no {name} {index}.")))
    };
    let (row_at, row) = child(node, row, "row")?;
    let (cell_at, cell) = child(row, column, "column")?;
    Ok((start + row_at + cell_at, cell))
}

fn op_steps(doc: &Node, op: &Op, by: Option<&Value>, taken: usize) -> Result<Vec<Step>, Failed> {
    Ok(match op {
        Op::ReplaceText {
            find,
            with,
            block,
            all,
        } => {
            let places = find_places(doc, block.as_deref(), find)?;
            let chosen = if *all { &places[..] } else { &places[..1] };
            let mut steps = Vec::new();
            for place in chosen.iter().rev() {
                steps.extend(replace_text(doc, *place, with, by)?);
            }
            steps
        }
        Op::InsertParagraph { text, after, style } => {
            let position = end_after(doc, after.as_deref())?;
            let id = new_id(doc, taken);
            let node = paragraph_of(text, style.as_deref(), Some(&id), by)?;
            vec![Step::replace(position, position, vec![node])]
        }
        Op::DeleteBlock { block } => {
            let (start, node) = block_start(doc, block)?;
            if let Some(by) = by.filter(|_| is_paragraph(node)) {
                return tracked::delete_paragraph(start, node, by);
            }
            let mut left = Vec::new();
            if doc.child_count() == 1 {
                left.push(paragraph_of("", None, Some(&new_id(doc, taken)), None)?);
            }
            vec![Step::replace(start, start + node.node_size(), left)]
        }
        Op::SetStyle { block, style } => vec![Step::Attr {
            pos: block_start(doc, block)?.0,
            attr: "style".to_owned(),
            value: json!(style),
        }],
        Op::FormatText {
            find,
            block,
            bold,
            italic,
            underline,
            color,
        } => {
            let (from, to) = find_places(doc, block.as_deref(), find)?[0];
            format_marks(*bold, *italic, *underline, color.as_deref())?
                .into_iter()
                .map(|mark| Step::AddMark { from, to, mark })
                .collect()
        }
        Op::InsertTable { rows, after } => {
            if rows.is_empty() || rows.iter().any(Vec::is_empty) {
                return Err(Failed("A table needs cells.".to_owned()));
            }
            let position = end_after(doc, after.as_deref())?;
            let table = table_of(rows, &new_id(doc, taken))?;
            vec![Step::replace(position, position, vec![table])]
        }
        Op::SetCell {
            table,
            row,
            column,
            text,
        } => {
            let (position, cell) = cell_position(doc, table, *row, *column)?;
            let paragraphs = cell.content().children().iter().all(is_paragraph);
            if let Some(by) = by.filter(|_| paragraphs) {
                return tracked::replace_cell(position, cell, text, by);
            }
            let end = position + cell.node_size() - 1;
            let paragraph = paragraph_of(text, None, None, None)?;
            vec![Step::replace(position + 1, end, vec![paragraph])]
        }
        Op::AcceptChanges { block } => return tracked::decide(doc, block.as_deref(), true),
        Op::RejectChanges { block } => return tracked::decide(doc, block.as_deref(), false),
    })
}

pub(crate) fn to_steps(doc: &Node, ops: &[Op], author: Option<&str>) -> Result<Vec<Value>, Failed> {
    let by = author.map(tracked::by);
    let mut doc = doc.clone();
    let mut all = Vec::new();
    for (taken, op) in ops.iter().enumerate() {
        for step in op_steps(&doc, op, by.as_ref(), taken)? {
            doc = step.apply(schema(), &doc)?;
            all.push(step.to_json(schema()));
        }
    }
    Ok(all)
}

fn block_json(node: &Node) -> Value {
    let kind = schema().node_name(node.kind());
    let id = block_id(node);
    if kind == "table" {
        let cells = |row: &Node| -> Vec<String> {
            let cells = row.content().children().iter();
            cells.map(Node::text_content).collect()
        };
        let rows: Vec<_> = node.content().children().iter().map(cells).collect();
        return json!({ "id": id, "kind": kind, "rows": rows });
    }
    json!({
        "id": id,
        "kind": kind,
        "style": node.attrs().get("style"),
        "text": node.text_content(),
    })
}

pub(crate) fn answer(model: &Model, query: &Query) -> Value {
    match query {
        Query::Read { block } => {
            let blocks: Vec<Value> = model
                .doc
                .content()
                .children()
                .iter()
                .filter(|node| block.is_none() || block.as_deref() == block_id(node))
                .map(block_json)
                .collect();
            json!({ "blocks": blocks })
        }
        Query::Check => json!({ "trackedChanges": tracked::count(&model.doc) }),
    }
}
