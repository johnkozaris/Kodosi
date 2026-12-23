use package::Pieces;
use serde_json::{Value, json};
use text::Step;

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
        let end = old_text.content().size();
        let step = Step::replace(0, end, new_text.content().children().to_vec());
        let steps = vec![step.to_json(schema())];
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
