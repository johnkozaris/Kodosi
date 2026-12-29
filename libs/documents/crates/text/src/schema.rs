use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{Attrs, Failed, Fragment, Mark, Node, failed};

pub type NodeId = usize;
pub type MarkId = usize;

#[derive(Deserialize)]
struct SchemaSpec {
    nodes: Vec<NodeSpec>,
    marks: Vec<MarkSpec>,
}

#[derive(Deserialize)]
struct NodeSpec {
    name: String,
    /// Nothing, or the name of a node or a group with `*` for any number and `+` for at least one.
    #[serde(default)]
    content: String,
    #[serde(default)]
    group: String,
    #[serde(default)]
    inline: bool,
    #[serde(default)]
    atom: bool,
    #[serde(default)]
    attrs: Map<String, Value>,
}

#[derive(Deserialize)]
struct MarkSpec {
    name: String,
    /// The marks that cannot stand beside this one. Without it, only the mark itself.
    excludes: Option<String>,
    #[serde(default)]
    attrs: Map<String, Value>,
}

#[derive(Debug)]
struct Attribute {
    name: String,
    default: Option<Value>,
    validate: Option<String>,
}

#[derive(Debug)]
struct NodeType {
    name: String,
    attrs: Vec<Attribute>,
    inline: bool,
    atom: bool,
    holds: Vec<NodeId>,
    needs_child: bool,
    holds_inline: bool,
}

#[derive(Debug)]
struct MarkType {
    name: String,
    attrs: Vec<Attribute>,
    excluded: Vec<MarkId>,
}

/// The nodes and marks of a document, from the same file as the editor's.
#[derive(Debug)]
pub struct Schema {
    nodes: Vec<NodeType>,
    marks: Vec<MarkType>,
}

fn attributes(spec: &Map<String, Value>) -> Vec<Attribute> {
    spec.iter()
        .map(|(name, attribute)| Attribute {
            name: name.clone(),
            default: attribute.get("default").cloned(),
            validate: attribute
                .get("validate")
                .and_then(Value::as_str)
                .map(str::to_owned),
        })
        .collect()
}

fn places<T>(all: &[T], is: impl Fn(&T) -> bool) -> Vec<usize> {
    let numbered = all.iter().enumerate();
    numbered
        .filter(|(_, one)| is(one))
        .map(|(id, _)| id)
        .collect()
}

impl Schema {
    /// # Panics
    /// If the schema that a crate brings along is not valid.
    pub fn built_in(json: &str) -> Self {
        let SchemaSpec { nodes, marks } = serde_json::from_str(json)
            .unwrap_or_else(|error| unreachable!("the schema is part of the program: {error}"));
        let is_inline = |node: &NodeSpec| node.inline || node.name == "text";
        Self {
            nodes: nodes
                .iter()
                .map(|node| {
                    let held = node.content.trim_end_matches(['*', '+']);
                    let holds = places(&nodes, |other| {
                        !held.is_empty() && (other.name == held || other.group == held)
                    });
                    assert_eq!(
                        holds.is_empty(),
                        held.is_empty(),
                        "nothing is called {held}"
                    );
                    NodeType {
                        name: node.name.clone(),
                        attrs: attributes(&node.attrs),
                        inline: is_inline(node),
                        atom: node.atom,
                        needs_child: node.content.ends_with('+'),
                        holds_inline: holds.first().is_some_and(|id| is_inline(&nodes[*id])),
                        holds,
                    }
                })
                .collect(),
            marks: marks
                .iter()
                .map(|mark| MarkType {
                    name: mark.name.clone(),
                    attrs: attributes(&mark.attrs),
                    excluded: places(&marks, |other| {
                        mark.excludes.as_ref().unwrap_or(&mark.name) == &other.name
                    }),
                })
                .collect(),
        }
    }

    pub(crate) fn node_id(&self, name: &str) -> Result<NodeId, Failed> {
        let found = self.nodes.iter().position(|node| node.name == name);
        found.ok_or_else(|| Failed(format!("There is no node type {name} in this schema")))
    }

    pub fn mark_id(&self, name: &str) -> Option<MarkId> {
        self.marks.iter().position(|mark| mark.name == name)
    }

    pub fn node_name(&self, id: NodeId) -> &str {
        &self.nodes[id].name
    }

    pub fn mark_name(&self, id: MarkId) -> &str {
        &self.marks[id].name
    }

    pub fn mark_in<'m>(&self, name: &str, marks: &'m [Mark]) -> Option<&'m Mark> {
        marks
            .iter()
            .find(|mark| self.mark_name(mark.kind()) == name)
    }

    pub(crate) fn is_leaf(&self, id: NodeId) -> bool {
        self.nodes[id].holds.is_empty()
    }

    pub(crate) fn is_atom(&self, id: NodeId) -> bool {
        self.is_leaf(id) || self.nodes[id].atom
    }

    pub(crate) fn is_inline(&self, id: NodeId) -> bool {
        self.nodes[id].inline
    }

    pub(crate) fn node_has_attrs(&self, id: NodeId) -> bool {
        !self.nodes[id].attrs.is_empty()
    }

    pub(crate) fn mark_has_attrs(&self, id: MarkId) -> bool {
        !self.marks[id].attrs.is_empty()
    }

    pub(crate) fn node_attrs(&self, id: NodeId, given: Option<&Value>) -> Result<Attrs, Failed> {
        compute_attrs(&self.nodes[id].attrs, given)
    }

    pub(crate) fn mark_attrs(&self, id: MarkId, given: Option<&Value>) -> Result<Attrs, Failed> {
        compute_attrs(&self.marks[id].attrs, given)
    }

    pub(crate) fn excludes(&self, mark: MarkId, other: MarkId) -> bool {
        self.marks[mark].excluded.contains(&other)
    }

    /// Only a node that holds text and what stands in it can give them marks.
    pub(crate) fn allows_marks(&self, node: NodeId) -> bool {
        self.nodes[node].holds_inline
    }

    fn holds(&self, node: NodeId, child: &Node) -> bool {
        self.nodes[node].holds.contains(&child.kind())
            && (child.marks().is_empty() || self.allows_marks(node))
    }

    pub(crate) fn valid_content(&self, node: NodeId, content: &Fragment) -> bool {
        (content.child_count() > 0 || !self.nodes[node].needs_child)
            && content
                .children()
                .iter()
                .all(|child| self.holds(node, child))
    }

    pub(crate) fn compatible_content(&self, node: NodeId, other: NodeId) -> bool {
        node == other
            || self.nodes[node]
                .holds
                .iter()
                .any(|kind| self.nodes[other].holds.contains(kind))
    }
}

fn compute_attrs(attrs: &[Attribute], given: Option<&Value>) -> Result<Attrs, Failed> {
    let mut built = Map::new();
    for attribute in attrs {
        let value = given.and_then(|given| given.get(&attribute.name));
        let Some(value) = value.or(attribute.default.as_ref()) else {
            return failed(format!(
                "No value supplied for attribute {}",
                attribute.name
            ));
        };
        if let Some(types) = &attribute.validate {
            // ProseMirror uses JavaScript's typeof with a separate type for null.
            let kind = match value {
                Value::Null => "null",
                Value::Bool(_) => "boolean",
                Value::Number(_) => "number",
                Value::String(_) => "string",
                Value::Array(_) | Value::Object(_) => "object",
            };
            if !types.split('|').any(|allowed| allowed == kind) {
                return failed(format!(
                    "Expected {types} for attribute {}, got {kind}",
                    attribute.name
                ));
            }
        }
        built.insert(attribute.name.clone(), value.clone());
    }
    Ok(built.into())
}
