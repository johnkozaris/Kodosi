use std::sync::Arc;

use serde_json::{Value, json};

use crate::{Failed, Node, Schema, failed};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fragment {
    content: Arc<[Node]>,
    size: usize,
}

impl Fragment {
    pub(crate) fn new(content: Vec<Node>) -> Self {
        let size = content.iter().map(Node::node_size).sum();
        Self {
            content: content.into(),
            size,
        }
    }

    pub fn from_array(nodes: Vec<Node>) -> Self {
        let mut joined: Vec<Node> = Vec::with_capacity(nodes.len());
        for node in nodes {
            match joined.last_mut() {
                Some(last) if node.is_text() && last.same_markup(&node) => {
                    *last = last.joined_text(&node);
                }
                _ => joined.push(node),
            }
        }
        Self::new(joined)
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn children(&self) -> &[Node] {
        &self.content
    }

    pub fn child_count(&self) -> usize {
        self.content.len()
    }

    pub fn child(&self, index: usize) -> Result<&Node, Failed> {
        self.content
            .get(index)
            .ok_or_else(|| Failed(format!("Index {index} out of range")))
    }

    pub fn maybe_child(&self, index: usize) -> Option<&Node> {
        self.content.get(index)
    }

    pub(crate) fn append(&self, other: &Self) -> Self {
        if other.size == 0 {
            return self.clone();
        }
        if self.size == 0 {
            return other.clone();
        }
        let mut content = self.content.to_vec();
        let mut rest = other.content.iter();
        if let (Some(last), Some(first)) = (content.last_mut(), other.content.first())
            && last.is_text()
            && last.same_markup(first)
        {
            *last = last.joined_text(first);
            rest.next();
        }
        content.extend(rest.cloned());
        Self {
            content: content.into(),
            size: self.size + other.size,
        }
    }

    pub(crate) fn cut(&self, from: usize, to: usize) -> Result<Self, Failed> {
        if from == 0 && to == self.size {
            return Ok(self.clone());
        }
        let mut result = Vec::new();
        let mut size = 0;
        if to > from {
            let mut position = 0;
            for child in self.content.iter() {
                if position >= to {
                    break;
                }
                let end = position + child.node_size();
                if end > from {
                    let child = if position < from || end > to {
                        if let Some(text) = child.units() {
                            child
                                .cut(from.saturating_sub(position), text.len().min(to - position))?
                        } else {
                            child.cut(
                                from.saturating_sub(position + 1),
                                child.content().size().min(to.saturating_sub(position + 1)),
                            )?
                        }
                    } else {
                        child.clone()
                    };
                    size += child.node_size();
                    result.push(child);
                }
                position = end;
            }
            if position < to {
                return failed("Cut outside of the fragment");
            }
        }
        Ok(Self {
            content: result.into(),
            size,
        })
    }

    pub(crate) fn cut_end(&self, from: usize) -> Result<Self, Failed> {
        self.cut(from, self.size)
    }

    pub(crate) fn replace_child(&self, index: usize, node: Node) -> Result<Self, Failed> {
        let Some(current) = self.content.get(index) else {
            return failed(format!("Index {index} out of range"));
        };
        let size = self.size + node.node_size() - current.node_size();
        let mut copy = self.content.to_vec();
        copy[index] = node;
        Ok(Self {
            content: copy.into(),
            size,
        })
    }

    pub(crate) fn find_index(&self, position: usize) -> Result<(usize, usize), Failed> {
        if position == 0 {
            return Ok((0, position));
        }
        if position == self.size {
            return Ok((self.content.len(), position));
        }
        if position > self.size {
            return failed(format!("Position {position} outside of fragment"));
        }
        let mut current = 0;
        for (index, child) in self.content.iter().enumerate() {
            let end = current + child.node_size();
            if end >= position {
                return Ok(if end == position {
                    (index + 1, end)
                } else {
                    (index, current)
                });
            }
            current = end;
        }
        failed(format!("Position {position} outside of fragment"))
    }

    pub fn to_json(&self, schema: &Schema) -> Value {
        if self.content.is_empty() {
            return Value::Null;
        }
        self.content
            .iter()
            .map(|node| node.to_json(schema))
            .collect()
    }

    pub fn from_json(schema: &Schema, json: Option<&Value>) -> Result<Self, Failed> {
        Self::from_json_at(schema, json, 0)
    }

    pub(crate) fn from_json_at(
        schema: &Schema,
        json: Option<&Value>,
        depth: usize,
    ) -> Result<Self, Failed> {
        match json {
            None | Some(Value::Null) => Ok(Self::default()),
            Some(Value::Array(nodes)) => Ok(Self::from_array(
                nodes
                    .iter()
                    .map(|node| Node::from_json_at(schema, node, depth))
                    .collect::<Result<_, _>>()?,
            )),
            Some(_) => failed("Invalid input for Fragment.fromJSON"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Slice {
    pub content: Fragment,
    pub open_start: usize,
    pub open_end: usize,
}

impl Slice {
    pub fn new(content: Fragment, open_start: usize, open_end: usize) -> Self {
        Self {
            content,
            open_start,
            open_end,
        }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn size(&self) -> usize {
        self.content
            .size()
            .saturating_sub(self.open_start + self.open_end)
    }

    pub(crate) fn insert_at(
        &self,
        schema: &Schema,
        position: usize,
        fragment: &Fragment,
    ) -> Result<Option<Self>, Failed> {
        let content = insert_into(
            schema,
            &self.content,
            position + self.open_start,
            fragment,
            as_signed(self.open_start) + 1,
            as_signed(self.open_end) + 1,
            None,
        )?;
        Ok(content.map(|content| Self::new(content, self.open_start, self.open_end)))
    }

    pub fn to_json(&self, schema: &Schema) -> Value {
        if self.content.size() == 0 {
            return Value::Null;
        }
        let mut json = json!({ "content": self.content.to_json(schema) });
        if self.open_start > 0 {
            json["openStart"] = json!(self.open_start);
        }
        if self.open_end > 0 {
            json["openEnd"] = json!(self.open_end);
        }
        json
    }

    pub fn from_json(schema: &Schema, json: Option<&Value>) -> Result<Self, Failed> {
        let Some(json) = json.filter(|json| !json.is_null()) else {
            return Ok(Self::empty());
        };
        let open = |name: &str| {
            json.get(name).map_or(Ok(0), |value| {
                value
                    .as_u64()
                    .and_then(|value| usize::try_from(value).ok())
                    .ok_or_else(|| Failed("Invalid input for Slice.fromJSON".to_owned()))
            })
        };
        Ok(Self::new(
            Fragment::from_json(schema, json.get("content"))?,
            open("openStart")?,
            open("openEnd")?,
        ))
    }
}

fn as_signed(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX - 1)
}

fn insert_into(
    schema: &Schema,
    content: &Fragment,
    distance: usize,
    insert: &Fragment,
    open_start: isize,
    open_end: isize,
    parent: Option<&Node>,
) -> Result<Option<Fragment>, Failed> {
    let (index, offset) = content.find_index(distance)?;
    let child = content.maybe_child(index);
    if offset == distance || child.is_some_and(Node::is_text) {
        let whole = content
            .cut(0, distance)?
            .append(insert)
            .append(&content.cut_end(distance)?);
        let closed = parent.filter(|_| open_start <= 0 && open_end <= 0);
        let fits = closed.is_none_or(|parent| schema.valid_content(parent.kind(), &whole));
        return Ok(fits.then_some(whole));
    }
    let Some(child) = child else {
        return failed("No node at the position");
    };
    let inner = insert_into(
        schema,
        child.content(),
        distance - offset - 1,
        insert,
        if index == 0 { open_start - 1 } else { 0 },
        if index + 1 == content.child_count() {
            open_end - 1
        } else {
            0
        },
        Some(child),
    )?;
    inner
        .map(|inner| content.replace_child(index, child.copy(inner)))
        .transpose()
}
