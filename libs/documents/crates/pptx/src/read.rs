use std::collections::HashMap;

use document::{Assets, Unreadable, hex};
use package::{
    Package, Pieces, Relation, Xml, child, children, relation_id, standalone, text_in, xml_of,
};
use roxmltree::Document;
use serde_json::{Map, Value, json};
use text::{Mark, Node, RunLook};

use crate::model::{Model, SHAPE_IDS, Shape, Slide, Sourced, number_in, schema};

pub(crate) const PRESENTATION: &str = "ppt/presentation.xml";
pub(crate) const LAYOUT_KIND: &str = "slideLayout";
const MASTER_KIND: &str = "slideMaster";
const TEXT_LEVELS: usize = 9;
const WHOLE_SCALE: f64 = 100_000.0;

fn broken(error: impl std::fmt::Display) -> Unreadable {
    Unreadable(error.to_string())
}

/// `roxmltree`'s `attribute("id")` matches any namespace, so it can return `r:id`.
pub(crate) fn slide_id<'a>(entry: Xml<'a, '_>) -> Option<&'a str> {
    entry
        .attributes()
        .find(|attribute| attribute.namespace().is_none() && attribute.name() == "id")
        .map(|attribute| attribute.value())
}

fn descendant<'a, 'input>(node: Xml<'a, 'input>, name: &str) -> Option<Xml<'a, 'input>> {
    node.descendants()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    pub rotation: i64,
}

pub(crate) fn frame_of(properties: Option<Xml<'_, '_>>) -> Option<Frame> {
    let transform = properties.and_then(|node| child(node, "xfrm"))?;
    let number = |node: Option<Xml<'_, '_>>, name: &str| {
        node.and_then(|node| node.attribute(name))
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    };
    let offset = child(transform, "off");
    let extent = child(transform, "ext");
    Some(Frame {
        x: number(offset, "x"),
        y: number(offset, "y"),
        width: number(extent, "cx"),
        height: number(extent, "cy"),
        rotation: transform
            .attribute("rot")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
    })
}

fn given_frame(element: Xml<'_, '_>) -> Option<Frame> {
    frame_of(child(element, "spPr").or_else(|| child(element, "grpSpPr")))
        .or_else(|| frame_of(Some(element)))
}

pub(crate) fn span_of(group: Xml<'_, '_>) -> Option<Frame> {
    if group.tag_name().name() != "grpSp" {
        return None;
    }
    let mut frames = Vec::new();
    let mut groups = vec![group];
    while let Some(group) = groups.pop() {
        for shape in group.children().filter(Xml::is_element) {
            match given_frame(shape) {
                Some(frame) => frames.push(frame),
                None if shape.tag_name().name() == "grpSp" => groups.push(shape),
                None => {}
            }
        }
    }
    let left = frames.iter().map(|frame| frame.x).min()?;
    let top = frames.iter().map(|frame| frame.y).min()?;
    let right = frames
        .iter()
        .map(|frame| frame.x.saturating_add(frame.width))
        .max()?;
    let bottom = frames
        .iter()
        .map(|frame| frame.y.saturating_add(frame.height))
        .max()?;
    Some(Frame {
        x: left,
        y: top,
        width: right.saturating_sub(left),
        height: bottom.saturating_sub(top),
        rotation: 0,
    })
}

fn color_of(fill: Option<Xml<'_, '_>>) -> Option<String> {
    let solid = fill.and_then(|node| child(node, "solidFill"))?;
    if let Some(color) = child(solid, "srgbClr") {
        return color.attribute("val").map(str::to_owned);
    }
    child(solid, "schemeClr")
        .and_then(|color| color.attribute("val"))
        .map(|name| format!("scheme:{name}"))
}

pub(crate) fn names_of<'a, 'input>(shape: Xml<'a, 'input>) -> Option<Xml<'a, 'input>> {
    shape
        .children()
        .filter(Xml::is_element)
        .find(|child| child.tag_name().name().starts_with("nv"))
        .and_then(|names| descendant(names, "cNvPr"))
}

fn placeholder_key(shape: Xml<'_, '_>) -> Option<String> {
    let placeholder = descendant(child(shape, "nvSpPr")?, "ph")?;
    let kind = placeholder.attribute("type").unwrap_or("body");
    let index = placeholder.attribute("idx").unwrap_or("0");
    Some(format!("{kind}:{index}"))
}

fn node(name: &str, attrs: Value, content: Vec<Node>) -> Result<Node, text::Failed> {
    Node::named(schema(), name, Some(&attrs), content)
}

pub(crate) fn run_look(properties: Xml<'_, '_>) -> RunLook {
    let on = |name: &str| matches!(properties.attribute(name), Some("1" | "true"));
    RunLook {
        bold: on("b"),
        italic: on("i"),
        underline: properties
            .attribute("u")
            .is_some_and(|value| value != "none"),
        color: color_of(Some(properties)),
        size: properties.attribute("sz").map(str::to_owned),
        font: child(properties, "latin")
            .and_then(|font| font.attribute("typeface"))
            .map(str::to_owned),
        ..RunLook::default()
    }
}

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
struct Inherited {
    master: HashMap<String, Placeholder>,
    layout: HashMap<String, Placeholder>,
    title: Levels,
    body: Levels,
    other: Levels,
}

impl Inherited {
    fn frame(&self, key: &str) -> Option<Frame> {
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

    fn text_look(&self, key: Option<&str>, body: Option<Xml<'_, '_>>) -> Value {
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

struct Reader<'p, 'file> {
    pieces: &'p mut Pieces,
    relations: &'p HashMap<String, Relation>,
    slides: &'p HashMap<String, String>,
    images: &'p mut HashMap<String, String>,
    package: &'p mut Package<'file>,
    assets: &'p mut Assets,
}

impl Reader<'_, '_> {
    fn text_tree(&mut self, body: Xml<'_, '_>) -> Result<Node, text::Failed> {
        let mut paragraphs = Vec::new();
        for paragraph in children(body, "p") {
            paragraphs.push(self.paragraph(paragraph)?);
        }
        if paragraphs.is_empty() {
            paragraphs.push(node("paragraph", json!({}), Vec::new())?);
        }
        node("doc", json!({}), paragraphs)
    }

    fn paragraph(&mut self, paragraph: Xml<'_, '_>) -> Result<Node, text::Failed> {
        let properties = child(paragraph, "pPr");
        let bullet = properties.is_some_and(|node| {
            child(node, "buChar").is_some() || child(node, "buAutoNum").is_some()
        });
        let attrs = json!({
            "align": properties.and_then(|node| node.attribute("algn")),
            "level": properties
                .and_then(|node| node.attribute("lvl"))
                .and_then(|level| level.parse::<u32>().ok())
                .unwrap_or(0),
            "bullet": bullet,
            "props": properties.map(|node| self.pieces.keep(xml_of(node))),
            "end": child(paragraph, "endParaRPr").map(|node| self.pieces.keep(xml_of(node))),
        });
        let mut inlines = Vec::new();
        for part in paragraph.children().filter(Xml::is_element) {
            match part.tag_name().name() {
                "pPr" | "endParaRPr" => {}
                "r" => self.run(part, &mut inlines)?,
                "br" => inlines.push(Node::named(schema(), "hardBreak", None, Vec::new())?),
                _ => {
                    let raw = self.pieces.keep(xml_of(part));
                    let attrs = json!({ "raw": raw, "text": text_in(part) });
                    inlines.push(node("inlineOpaque", attrs, Vec::new())?);
                }
            }
        }
        node("paragraph", attrs, inlines)
    }

    fn run(&mut self, run: Xml<'_, '_>, out: &mut Vec<Node>) -> Result<(), text::Failed> {
        let mut marks = Vec::new();
        if let Some(properties) = child(run, "rPr") {
            let props = self.pieces.keep(xml_of(properties));
            marks.push(Mark::named(
                schema(),
                "run",
                Some(&json!({ "props": props })),
            )?);
            marks.extend(run_look(properties).marks(schema())?);
            if let Some(link) =
                child(properties, "hlinkClick").and_then(|click| self.link_of(click))
            {
                marks.push(Mark::named(schema(), "link", Some(&link))?);
            }
        }
        if let Some(text) = child(run, "t")
            .and_then(|text| text.text())
            .filter(|text| !text.is_empty())
        {
            out.push(Node::text(schema(), text, marks)?);
        }
        Ok(())
    }

    fn shape(
        &mut self,
        element: Xml<'_, '_>,
        order: u64,
        inherited: &Inherited,
    ) -> Result<Option<Shape>, text::Failed> {
        let kind = match element.tag_name().name() {
            "sp" => "shape",
            "pic" => "picture",
            "graphicFrame" => "graphic",
            "grpSp" => "group",
            "cxnSp" => "connector",
            _ => return Ok(None),
        };
        let Some(names) = names_of(element) else {
            return Ok(None);
        };
        let properties = child(element, "spPr").or_else(|| child(element, "grpSpPr"));
        let placeholder = placeholder_key(element);
        let frame = given_frame(element)
            .or_else(|| span_of(element))
            .or_else(|| placeholder.as_ref().and_then(|key| inherited.frame(key)))
            .unwrap_or_default();
        let body = child(element, "txBody");
        let text = match body {
            Some(body) => Some(self.text_tree(body)?),
            None => None,
        };
        let look = body.map_or(Value::Null, |body| {
            inherited.text_look(placeholder.as_deref(), Some(body))
        });
        let asset = self.picture(element);
        let link = child(names, "hlinkClick").and_then(|click| self.link_of(click));
        let whole = standalone(element);
        let source = Document::parse(&whole)
            .is_ok()
            .then(|| self.pieces.keep(&whole));
        Ok(Some(Shape {
            id: names.attribute("id").unwrap_or_default().to_owned(),
            name: names.attribute("name").unwrap_or_default().to_owned(),
            kind: kind.to_owned(),
            placeholder,
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
            rotation: frame.rotation,
            geometry: properties
                .and_then(|node| child(node, "prstGeom"))
                .and_then(|node| node.attribute("prst"))
                .map(str::to_owned),
            fill: color_of(properties),
            line: properties.and_then(|node| color_of(child(node, "ln"))),
            asset,
            link,
            text,
            look,
            order,
            source,
        }))
    }

    fn link_of(&self, click: Xml<'_, '_>) -> Option<Value> {
        let action = click.attribute("action").unwrap_or_default();
        if let Some(jump) = action.strip_prefix("ppaction://hlinkshowjump?jump=") {
            return Some(json!({ "jump": jump }));
        }
        let relation = self.relations.get(relation_id(click, "id")?)?;
        if action.starts_with("ppaction://hlinksldjump") {
            return self
                .slides
                .get(&relation.target)
                .map(|slide| json!({ "slide": slide }));
        }
        (relation.external || relation.kind.ends_with("/hyperlink"))
            .then(|| json!({ "href": relation.target }))
    }

    fn picture(&mut self, element: Xml<'_, '_>) -> Option<String> {
        let blip = descendant(child(element, "blipFill")?, "blip")?;
        let image = self.relations.get(relation_id(blip, "embed")?)?;
        if image.external || !image.kind.ends_with("/image") {
            return None;
        }
        if let Some(asset) = self.images.get(&image.target) {
            return Some(asset.clone());
        }
        let bytes = self.package.bytes(&image.target)?;
        let asset = hex(&self.assets.put(&bytes));
        self.images.insert(image.target.clone(), asset.clone());
        Some(asset)
    }

    fn shapes(
        &mut self,
        root: Xml<'_, '_>,
        inherited: &Inherited,
    ) -> Result<Vec<Shape>, text::Failed> {
        let Some(tree) = descendant(root, "spTree") else {
            return Ok(Vec::new());
        };
        let mut shapes = Vec::new();
        for element in tree.children().filter(Xml::is_element) {
            let order = shapes.len() as u64;
            if let Some(shape) = self.shape(element, order, inherited)? {
                shapes.push(shape);
            }
        }
        Ok(shapes)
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

fn dimension(size: Option<Xml<'_, '_>>, name: &str) -> i64 {
    size.and_then(|size| size.attribute(name))
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

fn background_of(root: Xml<'_, '_>) -> Option<String> {
    let background = descendant(root, "bgPr")?;
    color_of(Some(background))
}

fn theme_of(package: &mut Package<'_>, relations: &HashMap<String, Relation>) -> Value {
    let Some(xml) = linked_part(relations, "theme").and_then(|part| package.text(part)) else {
        return Value::Null;
    };
    let Ok(parsed) = Document::parse(&xml) else {
        return Value::Null;
    };
    let Some(scheme) = descendant(parsed.root_element(), "clrScheme") else {
        return Value::Null;
    };
    let mut theme: Map<String, Value> = scheme
        .children()
        .filter(Xml::is_element)
        .filter_map(|color| {
            let value = color.first_element_child()?;
            let hex = value
                .attribute("val")
                .filter(|_| value.tag_name().name() == "srgbClr")
                .or_else(|| value.attribute("lastClr"))?;
            Some((color.tag_name().name().to_owned(), json!(hex)))
        })
        .collect();
    if let Some(fonts) = descendant(parsed.root_element(), "fontScheme") {
        for (part, name) in [("majorFont", "+mj-lt"), ("minorFont", "+mn-lt")] {
            let face = child(fonts, part)
                .and_then(|font| child(font, "latin"))
                .and_then(|latin| latin.attribute("typeface"));
            if let Some(face) = face {
                theme.insert(name.to_owned(), json!(face));
            }
        }
    }
    Value::Object(theme)
}

pub(crate) fn linked_part<'a>(
    relations: &'a HashMap<String, Relation>,
    kind: &str,
) -> Option<&'a str> {
    relations
        .values()
        .find(|relation| !relation.external && relation.kind.rsplit('/').next() == Some(kind))
        .map(|relation| relation.target.as_str())
}

fn layer(
    package: &mut Package<'_>,
    relations: &HashMap<String, Relation>,
    kind: &str,
) -> (Option<String>, HashMap<String, Relation>) {
    let Some(part) = linked_part(relations, kind) else {
        return Default::default();
    };
    (package.text(part), package.relations(part))
}

fn parse_layer(xml: Option<&str>) -> Result<Option<Document<'_>>, Unreadable> {
    xml.map(Document::parse).transpose().map_err(broken)
}

fn last_shape(root: Xml<'_, '_>) -> u64 {
    root.descendants()
        .filter(|node| node.is_element() && node.tag_name().name() == "cNvPr")
        .filter_map(|node| number_in(node.attribute("id")?, &SHAPE_IDS))
        .max()
        .unwrap_or(0)
}

fn inherited(master: Option<Xml<'_, '_>>, layout: Option<Xml<'_, '_>>) -> Inherited {
    let [title, body, other] = master.map_or_default(text_styles);
    Inherited {
        master: master.map_or_default(placeholders),
        layout: layout.map_or_default(placeholders),
        title,
        body,
        other,
    }
}

pub(crate) fn read(file: &[u8], assets: &mut Assets) -> Result<Model, Unreadable> {
    let mut package = Package::open(file).map_err(broken)?;
    let presentation_xml = package
        .text(PRESENTATION)
        .ok_or_else(|| Unreadable("the file has no presentation".to_owned()))?;
    let relations = package.relations(PRESENTATION);
    let presentation = Document::parse(&presentation_xml).map_err(broken)?;
    let root = presentation.root_element();
    let size = child(root, "sldSz");
    let mut model = Model {
        width: dimension(size, "cx"),
        height: dimension(size, "cy"),
        ..Model::default()
    };
    let list = child(root, "sldIdLst");
    let mut entries = Vec::new();
    let mut slide_ids = HashMap::new();
    for entry in list
        .iter()
        .flat_map(Xml::children)
        .filter(|node| node.has_tag_name("sldId"))
    {
        let part = relation_id(entry, "id")
            .and_then(|id| relations.get(id))
            .filter(|relation| !relation.external && relation.kind.ends_with("/slide"))
            .ok_or_else(|| Unreadable("a slide has no part".to_owned()))?;
        let id = slide_id(entry).ok_or_else(|| Unreadable("a slide has no id".to_owned()))?;
        entries.push((id, &part.target));
        slide_ids.insert(part.target.clone(), id.to_owned());
    }
    let mut images = HashMap::new();
    for (index, (id, part)) in entries.into_iter().enumerate() {
        let xml = package
            .text(part)
            .ok_or_else(|| Unreadable(format!("the part {part} is missing")))?;
        let parsed = Document::parse(&xml).map_err(broken)?;
        let slide_relations = package.relations(part);
        let (layout_xml, layout_relations) = layer(&mut package, &slide_relations, LAYOUT_KIND);
        let (master_xml, master_relations) = layer(&mut package, &layout_relations, MASTER_KIND);
        if model.theme.is_null() {
            model.theme = theme_of(&mut package, &master_relations);
        }
        let layout = parse_layer(layout_xml.as_deref())?;
        let master = parse_layer(master_xml.as_deref())?;
        let layout = layout.as_ref().map(Document::root_element);
        let master = master.as_ref().map(Document::root_element);
        let inherited = inherited(master, layout);
        let mut draw = |root: Xml<'_, '_>, relations: &HashMap<String, Relation>| {
            Reader {
                pieces: &mut model.pieces,
                relations,
                slides: &slide_ids,
                images: &mut images,
                package: &mut package,
                assets,
            }
            .shapes(root, &inherited)
            .map_err(broken)
        };
        let root = parsed.root_element();
        let shapes = draw(root, &slide_relations)?;
        let sources = Sourced::by_piece(&shapes);
        let background = background_of(root);
        let hides_master =
            |node: Xml<'_, '_>| matches!(node.attribute("showMasterSp"), Some("0" | "false"));
        let mut behind = Vec::new();
        if !hides_master(root) {
            if let Some(master) = master
                && !layout.is_some_and(hides_master)
            {
                behind.extend(draw(master, &master_relations)?);
            }
            if let Some(layout) = layout {
                behind.extend(draw(layout, &layout_relations)?);
            }
            behind.retain(|shape| shape.placeholder.is_none());
        }
        model.slides.push(Slide {
            id: id.to_owned(),
            part: Some(part.clone()),
            position: f64::from(u32::try_from(index).unwrap_or(0)),
            shapes,
            behind,
            background,
            text_look: inherited.text_look(None, None),
            last_shape: last_shape(parsed.root_element()),
            sources,
        });
    }
    Ok(model)
}
