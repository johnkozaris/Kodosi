use std::collections::HashMap;

use package::{Xml, child};
use serde_json::{Map, Value, json};

use super::{descendant, frame_of, placeholder_key, run_look};
use crate::model::Frame;

const TEXT_LEVELS: usize = 9;

const WHOLE_SCALE: f64 = 100_000.0;

type Levels = Vec<Map<String, Value>>;

fn merge_levels(levels: &mut Levels, list: Xml<'_, '_>) {
    levels.resize(TEXT_LEVELS, Map::new());
    for (index, level) in levels.iter_mut().enumerate() {
        let Some(properties) = child(list, &format!("lvl{}pPr", index + 1)) else {
            continue;
        };
        if let Some(align) = properties.attribute("algn") {
            level.insert("align".to_owned(), json!(align));
        }
        if let Some(margin) = properties.attribute("marL") {
            level.insert(
                "margin".to_owned(),
                json!(margin.parse::<i64>().unwrap_or(0)),
            );
        }
        if child(properties, "buNone").is_some() {
            level.insert("bullet".to_owned(), json!(false));
        } else if child(properties, "buChar").is_some() || child(properties, "buAutoNum").is_some()
        {
            level.insert("bullet".to_owned(), json!(true));
        }
        let Some(run) = child(properties, "defRPr") else {
            continue;
        };
        let look = run_look(run);
        for (name, value) in [("bold", run.attribute("b")), ("italic", run.attribute("i"))] {
            if let Some(value) = value {
                level.insert(name.to_owned(), json!(matches!(value, "1" | "true")));
            }
        }
        for (name, value) in [
            ("size", look.size),
            ("color", look.color),
            ("font", look.font),
        ] {
            if let Some(value) = value {
                level.insert(name.to_owned(), json!(value));
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Placeholder {
    frame: Option<Frame>,
    levels: Levels,
    anchor: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Inherited {
    master: HashMap<String, Placeholder>,
    layout: HashMap<String, Placeholder>,
    title: Levels,
    body: Levels,
    other: Levels,
}

impl Inherited {
    pub(super) fn frame(&self, key: &str) -> Option<Frame> {
        let frame = |list: &HashMap<String, Placeholder>| list.get(key).and_then(|hold| hold.frame);
        frame(&self.layout).or_else(|| frame(&self.master))
    }

    fn in_master(&self, key: &str) -> Option<&Placeholder> {
        let kind = key.split(':').next().unwrap_or(key);
        self.master.get(key).or_else(|| {
            self.master
                .iter()
                .find(|(other, _)| other.split(':').next() == Some(kind))
                .map(|(_, placeholder)| placeholder)
        })
    }

    pub(super) fn text_look(&self, key: Option<&str>, body: Option<Xml<'_, '_>>) -> Value {
        let kind = key.and_then(|key| key.split(':').next());
        let mut levels = match kind {
            Some("title" | "ctrTitle") => self.title.clone(),
            Some("dt" | "ftr" | "sldNum") | None => self.other.clone(),
            Some(_) => self.body.clone(),
        };
        levels.resize(TEXT_LEVELS, Map::new());
        let mut anchor = None;
        let held = key.map_or([None, None], |key| {
            [self.in_master(key), self.layout.get(key)]
        });
        for placeholder in held.into_iter().flatten() {
            for (target, level) in levels.iter_mut().zip(&placeholder.levels) {
                target.extend(level.clone());
            }
            anchor = placeholder.anchor.clone().or(anchor);
        }
        if let Some(list) = body.and_then(|body| child(body, "lstStyle")) {
            merge_levels(&mut levels, list);
        }
        let properties = body.and_then(|body| child(body, "bodyPr"));
        let scale = properties
            .and_then(|node| child(node, "normAutofit"))
            .and_then(|fit| fit.attribute("fontScale"))
            .and_then(|scale| scale.parse::<f64>().ok())
            .map(|scale| scale / WHOLE_SCALE);
        json!({
            "levels": levels,
            "anchor": properties.and_then(|node| node.attribute("anchor")).map(str::to_owned).or(anchor),
            "scale": scale,
        })
    }
}

fn placeholders(root: Xml<'_, '_>) -> HashMap<String, Placeholder> {
    root.descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "sp")
        .filter_map(|shape| {
            let body = child(shape, "txBody");
            let mut levels = Levels::new();
            if let Some(list) = body.and_then(|body| child(body, "lstStyle")) {
                merge_levels(&mut levels, list);
            }
            let placeholder = Placeholder {
                frame: frame_of(child(shape, "spPr")),
                levels,
                anchor: body
                    .and_then(|body| child(body, "bodyPr"))
                    .and_then(|properties| properties.attribute("anchor"))
                    .map(str::to_owned),
            };
            Some((placeholder_key(shape)?, placeholder))
        })
        .collect()
}

fn text_styles(root: Xml<'_, '_>) -> [Levels; 3] {
    let mut styles = [Levels::new(), Levels::new(), Levels::new()];
    if let Some(list) = descendant(root, "txStyles") {
        for (levels, name) in styles
            .iter_mut()
            .zip(["titleStyle", "bodyStyle", "otherStyle"])
        {
            if let Some(style) = child(list, name) {
                merge_levels(levels, style);
            }
        }
    }
    styles
}

pub(super) fn inherited(master: Option<Xml<'_, '_>>, layout: Option<Xml<'_, '_>>) -> Inherited {
    let [title, body, other] = master.map_or_default(text_styles);
    Inherited {
        master: master.map_or_default(placeholders),
        layout: layout.map_or_default(placeholders),
        title,
        body,
        other,
    }
}
