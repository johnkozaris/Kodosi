use document::Ordered;
use package::Pieces;
use serde_json::{Value, json};
use text::{Node, Step, diff::changed, merge::one_to_one};

use crate::model::{Change, Model, Shape, ShapeFields, Slide, schema};

fn same_shape(old: &Shape, new: &Shape) -> bool {
    old.name == new.name
        && old.kind == new.kind
        && old.placeholder == new.placeholder
        && old.geometry == new.geometry
        && old.asset == new.asset
        && old.link == new.link
        && old.look == new.look
        && old.text.is_some() == new.text.is_some()
}

fn stack<'s>(slide: &'s Slide, other: &Slide) -> Vec<&'s str> {
    let mut shapes: Vec<&Shape> = slide
        .shapes
        .iter()
        .filter(|shape| other.shapes.iter().any(|known| known.id == shape.id))
        .collect();
    shapes.sort_by_key(|shape| shape.order);
    shapes.iter().map(|shape| shape.id.as_str()).collect()
}

fn stacked_anew(old: &Slide, new: &Slide) -> bool {
    stack(old, new) != stack(new, old)
        || new.shapes.iter().any(|shape| {
            old.shapes
                .iter()
                .find(|known| known.id == shape.id)
                .is_none_or(|known| !same_shape(known, shape))
        })
}

fn added(slide: &str, shape: &Shape, pieces: &Pieces) -> Change {
    Change::AddShape {
        slide: slide.to_owned(),
        shape: shape.clone(),
        keep: pieces.named_in(&json!(shape)),
    }
}

/// A step for each paragraph that differs, from the last one to the first, so that every place stays right.
fn paragraph_steps(old: &[Node], new: &[Node]) -> Vec<Value> {
    let keys = |paragraphs: &[Node]| -> Vec<String> {
        let paragraphs = paragraphs.iter();
        paragraphs
            .map(|node| node.to_json(schema()).to_string())
            .collect()
    };
    let place = |paragraph: usize| old[..paragraph].iter().map(Node::node_size).sum();
    let hunks = one_to_one(changed(&keys(old), &keys(new)));
    let steps = hunks.into_iter().rev().map(|(before, after)| {
        let nodes = new[after].to_vec();
        Step::replace(place(before.start), place(before.end), nodes).to_json(schema())
    });
    steps.collect()
}

fn shape_changes(
    slide: &str,
    old: &Shape,
    new: &Shape,
    stacked: bool,
    pieces: &Pieces,
    out: &mut Vec<Change>,
) {
    if !same_shape(old, new) {
        out.push(Change::RemoveShape {
            slide: slide.to_owned(),
            shape: old.id.clone(),
        });
        out.push(added(slide, new, pieces));
        return;
    }
    let mut fields = ShapeFields::default();
    let (from, to) = (old.frame, new.frame);
    if (from.x, from.y) != (to.x, to.y) {
        (fields.x, fields.y) = (Some(to.x), Some(to.y));
    }
    if (from.width, from.height) != (to.width, to.height) {
        (fields.width, fields.height) = (Some(to.width), Some(to.height));
    }
    if from.rotation != to.rotation {
        fields.rotation = Some(to.rotation);
    }
    if old.fill != new.fill {
        fields.fill = Some(new.fill.clone());
    }
    if old.line != new.line {
        fields.line = Some(new.line.clone());
    }
    if stacked && old.order != new.order {
        fields.order = Some(new.order);
    }
    if fields != ShapeFields::default() {
        out.push(Change::Shape {
            slide: slide.to_owned(),
            shape: new.id.clone(),
            fields,
        });
    }
    if let (true, Some(old_text), Some(new_text)) = (old.text != new.text, &old.text, &new.text) {
        let steps = paragraph_steps(old_text.content().children(), new_text.content().children());
        let keep = pieces.named_in(&Value::from(steps.clone()));
        out.push(Change::Text {
            slide: slide.to_owned(),
            shape: new.id.clone(),
            steps,
            keep,
        });
    }
}

pub(crate) fn compare(from: &Model, to: &Model) -> Vec<Change> {
    let mut changes = Vec::new();
    for slide in &to.slides {
        let Some(old) = from.slide(&slide.id) else {
            changes.push(Change::AddSlide {
                slide: slide.id.clone(),
                position: slide.position,
            });
            for shape in &slide.shapes {
                changes.push(added(&slide.id, shape, &to.pieces));
            }
            continue;
        };
        if old.position.total_cmp(&slide.position).is_ne() {
            changes.push(Change::MoveSlide {
                slide: slide.id.clone(),
                position: slide.position,
            });
        }
        let stacked = stacked_anew(old, slide);
        for shape in &slide.shapes {
            match old.shapes.iter().find(|known| known.id == shape.id) {
                Some(known) => {
                    shape_changes(&slide.id, known, shape, stacked, &to.pieces, &mut changes);
                }
                None => changes.push(added(&slide.id, shape, &to.pieces)),
            }
        }
        for shape in &old.shapes {
            if !slide.shapes.iter().any(|known| known.id == shape.id) {
                changes.push(Change::RemoveShape {
                    slide: slide.id.clone(),
                    shape: shape.id.clone(),
                });
            }
        }
    }
    for slide in &from.slides {
        if to.slide(&slide.id).is_none() {
            changes.push(Change::RemoveSlide {
                slide: slide.id.clone(),
            });
        }
    }
    changes
}

/// The slide that a change is about, and the shape on it. The order of the slides is about none.
fn place_of(change: &Change) -> Option<(&str, Option<&str>)> {
    match change {
        Change::Shape { slide, shape, .. }
        | Change::Text { slide, shape, .. }
        | Change::RemoveShape { slide, shape } => Some((slide, Some(shape))),
        Change::AddShape { slide, shape, .. } => Some((slide, Some(&shape.id))),
        Change::AddSlide { slide, .. } | Change::RemoveSlide { slide } => Some((slide, None)),
        Change::MoveSlide { .. } | Change::Ops { .. } | Change::Group { .. } => None,
    }
}

fn set_the_same(one: &ShapeFields, other: &ShapeFields) -> bool {
    let (one, other) = (json!(one), json!(other));
    let fields = one.as_object().zip(other.as_object());
    fields.is_some_and(|(one, other)| one.keys().any(|name| other.contains_key(name)))
}

fn meet(written: &Change, here: &Change) -> bool {
    if let Change::Group { changes } = here {
        return changes.iter().any(|here| meet(written, here));
    }
    let (Some((slide, shape)), Some((own_slide, own_shape))) = (place_of(written), place_of(here))
    else {
        return false;
    };
    let same_shape = shape.is_none() || own_shape.is_none() || shape == own_shape;
    slide == own_slide
        && same_shape
        && match (written, here) {
            (Change::Shape { fields, .. }, Change::Shape { fields: own, .. }) => {
                set_the_same(fields, own)
            }
            (Change::Shape { .. }, Change::Text { .. })
            | (Change::Text { .. }, Change::Shape { .. }) => false,
            _ => true,
        }
}

/// Whether another program changed only what nobody changed here since it read the file.
pub(crate) fn can_merge(written: &[Change], since: &[Ordered<Change>]) -> bool {
    let mut here = since.iter().filter(|ordered| !ordered.from_file());
    !here.any(|ordered| written.iter().any(|change| meet(change, &ordered.change)))
}
