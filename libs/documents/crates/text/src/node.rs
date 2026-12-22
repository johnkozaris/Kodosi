use std::sync::Arc;

use serde_json::{Map, Value, json};

use crate::{Failed, Fragment, MarkId, NodeId, ResolvedPos, Schema, Slice, failed, replace};

const MOST_DEPTH: usize = 128;

pub type Attrs = Arc<Map<String, Value>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    kind: MarkId,
    attrs: Attrs,
}

impl Mark {
    pub fn kind(&self) -> MarkId {
        self.kind
    }

    pub fn attrs(&self) -> &Attrs {
        &self.attrs
    }

    pub fn named(schema: &Schema, name: &str, attrs: Option<&Value>) -> Result<Self, Failed> {
        let Some(kind) = schema.mark_id(name) else {
            return failed(format!("There is no mark type {name} in this schema"));
        };
        Ok(Self {
            kind,
            attrs: schema.mark_attrs(kind, attrs)?,
        })
    }

    pub fn text_attr(&self, name: &str) -> Option<&str> {
        self.attrs.get(name).and_then(Value::as_str)
    }

    pub fn from_json(schema: &Schema, json: &Value) -> Result<Self, Failed> {
        Self::named(
            schema,
            json["type"].as_str().unwrap_or_default(),
            json.get("attrs"),
        )
    }

    pub fn to_json(&self, schema: &Schema) -> Value {
        let mut json = json!({ "type": schema.mark_name(self.kind) });
        if schema.mark_has_attrs(self.kind) {
            json["attrs"] = Value::Object(self.attrs.as_ref().clone());
        }
        json
    }

    pub(crate) fn add_to_set(&self, schema: &Schema, set: &[Self]) -> Vec<Self> {
        let mut copy: Option<Vec<Self>> = None;
        let mut placed = false;
        for (index, other) in set.iter().enumerate() {
            if self == other {
                return set.to_vec();
            }
            if schema.excludes(self.kind, other.kind) {
                copy.get_or_insert_with(|| set[..index].to_vec());
            } else if schema.excludes(other.kind, self.kind) {
                return set.to_vec();
            } else {
                if !placed && other.kind > self.kind {
                    copy.get_or_insert_with(|| set[..index].to_vec())
                        .push(self.clone());
                    placed = true;
                }
                if let Some(copy) = copy.as_mut() {
                    copy.push(other.clone());
                }
            }
        }
        let mut copy = copy.unwrap_or_else(|| set.to_vec());
        if !placed {
            copy.push(self.clone());
        }
        copy
    }

    pub(crate) fn remove_from_set(&self, set: &[Self]) -> Vec<Self> {
        set.iter().position(|mark| mark == self).map_or_else(
            || set.to_vec(),
            |index| [&set[..index], &set[index + 1..]].concat(),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Inner {
    kind: NodeId,
    attrs: Attrs,
    content: Fragment,
    marks: Arc<[Mark]>,
    text: Option<Arc<[u16]>>,
    leaf: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node(Arc<Inner>);

impl Node {
    fn build(
        schema: &Schema,
        name: &str,
        attrs: Option<&Value>,
        content: Fragment,
        mut marks: Vec<Mark>,
    ) -> Result<Self, Failed> {
        let kind = schema.node_id(name)?;
        marks.sort_by_key(Mark::kind);
        Ok(Self(Arc::new(Inner {
            kind,
            attrs: schema.node_attrs(kind, attrs)?,
            content,
            marks: marks.into(),
            text: None,
            leaf: schema.is_leaf(kind),
        })))
    }

    pub fn named(
        schema: &Schema,
        name: &str,
        attrs: Option<&Value>,
        content: Vec<Self>,
    ) -> Result<Self, Failed> {
        Self::build(
            schema,
            name,
            attrs,
            Fragment::from_array(content),
            Vec::new(),
        )
    }

    /// What stands in a line beside the text, such as a picture or a break.
    pub fn leaf(
        schema: &Schema,
        name: &str,
        attrs: Option<&Value>,
        marks: Vec<Mark>,
    ) -> Result<Self, Failed> {
        Self::build(schema, name, attrs, Fragment::default(), marks)
    }

    pub fn text(schema: &Schema, text: &str, mut marks: Vec<Mark>) -> Result<Self, Failed> {
        if text.is_empty() {
            return failed("Empty text nodes are not allowed");
        }
        marks.sort_by_key(Mark::kind);
        Ok(Self(Arc::new(Inner {
            kind: schema.node_id("text")?,
            attrs: Attrs::default(),
            content: Fragment::default(),
            marks: marks.into(),
            text: Some(text.encode_utf16().collect()),
            leaf: true,
        })))
    }

    pub fn kind(&self) -> NodeId {
        self.0.kind
    }

    pub fn attrs(&self) -> &Attrs {
        &self.0.attrs
    }

    pub fn content(&self) -> &Fragment {
        &self.0.content
    }

    pub fn marks(&self) -> &[Mark] {
        &self.0.marks
    }

    pub fn is_text(&self) -> bool {
        self.0.text.is_some()
    }

    pub fn is_leaf(&self) -> bool {
        self.0.leaf
    }

    pub(crate) fn units(&self) -> Option<&[u16]> {
        self.0.text.as_deref()
    }

    pub fn text_of(&self) -> Option<String> {
        self.units().map(String::from_utf16_lossy)
    }

    pub fn text_content(&self) -> String {
        self.text_of().unwrap_or_else(|| {
            self.content()
                .children()
                .iter()
                .map(Self::text_content)
                .collect()
        })
    }

    pub fn node_size(&self) -> usize {
        match &self.0.text {
            Some(text) => text.len(),
            None if self.0.leaf => 1,
            None => 2 + self.0.content.size(),
        }
    }

    pub fn child_count(&self) -> usize {
        self.0.content.child_count()
    }

    pub fn child(&self, index: usize) -> Result<&Self, Failed> {
        self.0.content.child(index)
    }

    pub fn maybe_child(&self, index: usize) -> Option<&Self> {
        self.0.content.maybe_child(index)
    }

    pub(crate) fn same_markup(&self, other: &Self) -> bool {
        self.0.kind == other.0.kind
            && self.0.attrs == other.0.attrs
            && self.0.marks == other.0.marks
    }

    fn changed(&self, change: impl FnOnce(&mut Inner)) -> Self {
        let mut inner = Inner::clone(&self.0);
        change(&mut inner);
        Self(Arc::new(inner))
    }

    pub(crate) fn copy(&self, content: Fragment) -> Self {
        self.changed(|inner| inner.content = content)
    }

    pub(crate) fn with_marks(&self, marks: Vec<Mark>) -> Self {
        self.changed(|inner| inner.marks = marks.into())
    }

    /// The node alone, without what it holds.
    pub(crate) fn with_attrs(&self, schema: &Schema, attrs: &Value) -> Result<Self, Failed> {
        let attrs = schema.node_attrs(self.kind(), Some(attrs))?;
        Ok(self.changed(|inner| {
            inner.attrs = attrs;
            inner.content = Fragment::default();
        }))
    }

    fn with_units(&self, text: Arc<[u16]>) -> Self {
        self.changed(|inner| inner.text = Some(text))
    }

    pub(crate) fn joined_text(&self, other: &Self) -> Self {
        let left = self.units().unwrap_or_default();
        let right = other.units().unwrap_or_default();
        self.with_units([left, right].concat().into())
    }

    pub(crate) fn cut(&self, from: usize, to: usize) -> Result<Self, Failed> {
        if let Some(text) = self.units() {
            if from == 0 && to == text.len() {
                return Ok(self.clone());
            }
            let Some(part) = text.get(from..to) else {
                return failed("Cut outside of text");
            };
            return Ok(self.with_units(part.into()));
        }
        if from == 0 && to == self.content().size() {
            return Ok(self.clone());
        }
        Ok(self.copy(self.content().cut(from, to)?))
    }

    pub fn slice(&self, from: usize, to: usize) -> Result<Slice, Failed> {
        if from == to {
            return Ok(Slice::empty());
        }
        let start = self.resolve(from)?;
        let end = self.resolve(to)?;
        let depth = start.shared_depth(to);
        let node_start = start.start(depth);
        let node = start.node(depth);
        let content = node
            .content()
            .cut(start.pos() - node_start, end.pos() - node_start)?;
        Ok(Slice::new(
            content,
            start.depth() - depth,
            end.depth() - depth,
        ))
    }

    pub fn replace(
        &self,
        schema: &Schema,
        from: usize,
        to: usize,
        slice: &Slice,
    ) -> Result<Self, Failed> {
        replace::replace(schema, &self.resolve(from)?, &self.resolve(to)?, slice)
    }

    pub fn node_at(&self, mut position: usize) -> Result<Option<Self>, Failed> {
        let mut node = self.clone();
        loop {
            let (index, offset) = node.content().find_index(position)?;
            let Some(child) = node.maybe_child(index).cloned() else {
                return Ok(None);
            };
            if offset == position || child.is_text() {
                return Ok(Some(child));
            }
            position -= offset + 1;
            node = child;
        }
    }

    pub fn resolve(&self, position: usize) -> Result<ResolvedPos, Failed> {
        ResolvedPos::resolve(self, position)
    }

    pub fn to_json(&self, schema: &Schema) -> Value {
        let mut json = json!({ "type": schema.node_name(self.kind()) });
        if schema.node_has_attrs(self.kind()) {
            json["attrs"] = Value::Object(self.attrs().as_ref().clone());
        }
        if self.content().size() > 0 {
            json["content"] = self.content().to_json(schema);
        }
        if !self.marks().is_empty() {
            json["marks"] = self
                .marks()
                .iter()
                .map(|mark| mark.to_json(schema))
                .collect();
        }
        if let Some(text) = self.text_of() {
            json["text"] = Value::String(text);
        }
        json
    }

    pub fn from_json(schema: &Schema, json: &Value) -> Result<Self, Failed> {
        Self::from_json_at(schema, json, 0)
    }

    pub(crate) fn from_json_at(
        schema: &Schema,
        json: &Value,
        depth: usize,
    ) -> Result<Self, Failed> {
        if depth > MOST_DEPTH {
            return failed("The document is nested too deep");
        }
        let marks = match json.get("marks") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(marks)) => marks
                .iter()
                .map(|mark| Mark::from_json(schema, mark))
                .collect::<Result<_, _>>()?,
            Some(_) => return failed("Invalid mark data for Node.fromJSON"),
        };
        let name = json["type"].as_str().unwrap_or_default();
        if name == "text" {
            let Some(text) = json["text"].as_str() else {
                return failed("Invalid text node in JSON");
            };
            return Self::text(schema, text, marks);
        }
        let content = Fragment::from_json_at(schema, json.get("content"), depth + 1)?;
        Self::build(schema, name, json.get("attrs"), content, marks)
    }
}
