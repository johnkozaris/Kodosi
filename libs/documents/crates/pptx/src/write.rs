use std::{collections::HashMap, fmt::Write as _};

use document::{Assets, Unreadable, Unwritable};
use package::{
    Edit, Edits, Pieces, RELATIONSHIPS, Relation, Xml, appended, attributes_but, child, children,
    escape, namespaces_of, read_piece, relation_id, spliced, tag_name, xml_of,
};
use roxmltree::Document;
use serde_json::Value;
use text::{Mark, Node, RunLook};

use crate::{
    blank::{DRAWING, MAIN, SLIDE_TYPE, slide_xml},
    model::{Model, Shape, Slide, schema},
    read::{self, PRESENTATION, names_of, run_look},
};

const FILLS: [&str; 6] = [
    "noFill",
    "solidFill",
    "gradFill",
    "blipFill",
    "pattFill",
    "grpFill",
];

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

fn fill_xml(color: &str) -> String {
    color.strip_prefix("scheme:").map_or_else(
        || {
            format!(
                r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#,
                escape(color)
            )
        },
        |name| {
            format!(
                r#"<a:solidFill><a:schemeClr val="{}"/></a:solidFill>"#,
                escape(name)
            )
        },
    )
}

struct Out<'m> {
    pieces: &'m Pieces,
    namespaces: String,
}

impl Out<'_> {
    fn parse_piece<T>(&self, xml: &str, read: impl FnOnce(Xml<'_, '_>) -> T) -> Result<T, String> {
        read_piece(xml, &self.namespaces, |pieces| {
            pieces.first_element_child().map(read)
        })?
        .ok_or_else(|| "an empty piece".to_owned())
    }

    fn run_props(&self, marks: &[Mark]) -> Result<String, String> {
        let wanted = RunLook::of(schema(), marks);
        let run = schema().mark_in("run", marks);
        let Some(name) = run.and_then(|mark| mark.text_attr("props")) else {
            return Ok(new_run_props(&wanted, "", ""));
        };
        let raw = self.pieces.xml(name)?;
        self.parse_piece(raw, |properties| {
            if run_look(properties) == wanted {
                return raw.to_owned();
            }
            let attributes = attributes_but(properties, &["b", "i", "u", "sz"]);
            let kept: String = properties
                .children()
                .filter(Xml::is_element)
                .filter(|part| !matches!(part.tag_name().name(), "solidFill" | "latin"))
                .map(xml_of)
                .collect();
            new_run_props(&wanted, &attributes, &kept)
        })
    }

    fn paragraph(&self, paragraph: &Node) -> Result<String, String> {
        let attrs = paragraph.attrs();
        let mut xml = String::from("<a:p>");
        xml.push_str(&self.paragraph_props(paragraph)?);
        for child in paragraph.content().children() {
            if let Some(text) = child.text_of() {
                let _ = write!(
                    xml,
                    "<a:r>{}<a:t>{}</a:t></a:r>",
                    self.run_props(child.marks())?,
                    escape(&text)
                );
            } else if schema().node_name(child.kind()) == "hardBreak" {
                xml.push_str("<a:br/>");
            } else {
                let name = child
                    .attrs()
                    .get("raw")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                xml.push_str(self.pieces.xml(name)?);
            }
        }
        if let Some(end) = attrs.get("end").and_then(Value::as_str) {
            xml.push_str(self.pieces.xml(end)?);
        }
        xml.push_str("</a:p>");
        Ok(xml)
    }

    fn paragraph_props(&self, paragraph: &Node) -> Result<String, String> {
        let attrs = paragraph.attrs();
        let align = attrs.get("align").and_then(Value::as_str);
        let level = attrs.get("level").and_then(Value::as_u64).unwrap_or(0);
        let mut look = String::new();
        if level > 0 {
            let _ = write!(look, r#" lvl="{level}""#);
        }
        if let Some(align) = align {
            let _ = write!(look, r#" algn="{}""#, escape(align));
        }
        let Some(name) = attrs.get("props").and_then(Value::as_str) else {
            return Ok(if look.is_empty() {
                look
            } else {
                format!("<a:pPr{look}/>")
            });
        };
        let raw = self.pieces.xml(name)?;
        self.parse_piece(raw, |properties| {
            let stated = properties
                .attribute("lvl")
                .and_then(|level| level.parse::<u64>().ok());
            if properties.attribute("algn") == align && stated.unwrap_or(0) == level {
                return raw.to_owned();
            }
            let kept = attributes_but(properties, &["algn", "lvl"]);
            let held: String = properties.children().map(xml_of).collect();
            format!("<a:pPr{kept}{look}>{held}</a:pPr>")
        })
    }

    fn paragraphs(&self, tree: &Node) -> Result<String, String> {
        tree.content()
            .children()
            .iter()
            .map(|paragraph| self.paragraph(paragraph))
            .collect()
    }
}

fn new_run_props(look: &RunLook, attributes: &str, children: &str) -> String {
    let mut attributes = attributes.to_owned();
    if look.bold {
        attributes.push_str(r#" b="1""#);
    }
    if look.italic {
        attributes.push_str(r#" i="1""#);
    }
    if look.underline {
        attributes.push_str(r#" u="sng""#);
    }
    if let Some(size) = &look.size {
        let _ = write!(attributes, r#" sz="{}""#, escape(size));
    }
    let mut inner = look.color.as_deref().map_or_default(fill_xml);
    if let Some(font) = &look.font {
        let _ = write!(inner, r#"<a:latin typeface="{}"/>"#, escape(font));
    }
    inner.push_str(children);
    match (attributes.is_empty(), inner.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("<a:rPr{attributes}/>"),
        _ => format!("<a:rPr{attributes}>{inner}</a:rPr>"),
    }
}

fn shape_id(element: Xml<'_, '_>) -> Option<String> {
    names_of(element)?.attribute("id").map(str::to_owned)
}

fn frame_xml(shape: &Shape, children: Option<&read::Frame>) -> String {
    let rotation = if shape.rotation == 0 {
        String::new()
    } else {
        format!(r#" rot="{}""#, shape.rotation)
    };
    let children = children.map_or_else(String::new, |span| {
        format!(
            r#"<a:chOff x="{}" y="{}"/><a:chExt cx="{}" cy="{}"/>"#,
            span.x, span.y, span.width, span.height
        )
    });
    format!(
        r#"<a:xfrm{rotation}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/>{children}</a:xfrm>"#,
        shape.x, shape.y, shape.width, shape.height
    )
}

fn moved_frame(transform: Xml<'_, '_>, shape: &Shape) -> String {
    let named = |name: &str| {
        child(transform, name).map_or_else(|| format!("a:{name}"), |part| tag_name(part).to_owned())
    };
    let name = tag_name(transform);
    let mut frame = format!("<{name}{}", attributes_but(transform, &["rot"]));
    if shape.rotation != 0 {
        let _ = write!(frame, r#" rot="{}""#, shape.rotation);
    }
    let _ = write!(
        frame,
        r#"><{} x="{}" y="{}"/><{} cx="{}" cy="{}"/>"#,
        named("off"),
        shape.x,
        shape.y,
        named("ext"),
        shape.width,
        shape.height
    );
    for part in transform
        .children()
        .filter(|part| part.is_element() && !matches!(part.tag_name().name(), "off" | "ext"))
    {
        frame.push_str(xml_of(part));
    }
    let _ = write!(frame, "</{name}>");
    frame
}

fn added_properties(
    properties: Xml<'_, '_>,
    frame: Option<String>,
    fill: Option<String>,
) -> Vec<Edit> {
    let Some(first) = properties.first_element_child() else {
        let added: String = frame.into_iter().chain(fill).collect();
        return if added.is_empty() {
            Vec::new()
        } else {
            vec![appended(properties, added)]
        };
    };
    let start = first.range().start;
    let after_outline = properties
        .children()
        .rfind(|child| {
            child.is_element()
                && matches!(child.tag_name().name(), "xfrm" | "custGeom" | "prstGeom")
        })
        .map_or(start, |outline| outline.range().end);
    frame
        .map(|frame| (start..start, frame))
        .into_iter()
        .chain(fill.map(|fill| (after_outline..after_outline, fill)))
        .collect()
}

fn new_shape_xml(out: &Out<'_>, shape: &Shape) -> Result<String, String> {
    let body = match &shape.text {
        Some(tree) => format!(
            "<p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody>",
            out.paragraphs(tree)?
        ),
        None => String::new(),
    };
    let fill = shape.fill.as_deref().map_or_default(fill_xml);
    Ok(format!(
        concat!(
            r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{name}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>"#,
            r#"<p:spPr>{frame}<a:prstGeom prst="{geometry}"><a:avLst/></a:prstGeom>{fill}</p:spPr>{body}</p:sp>"#,
        ),
        id = escape(&shape.id),
        name = escape(&shape.name),
        frame = frame_xml(shape, None),
        geometry = escape(shape.geometry.as_deref().unwrap_or("rect")),
        fill = fill,
        body = body,
    ))
}

fn patch_shape(
    out: &Out<'_>,
    element: Xml<'_, '_>,
    old: Option<&Shape>,
    new: &Shape,
    edits: &mut Vec<Edit>,
) -> Result<(), String> {
    let same_frame = old.is_some_and(|old| {
        (old.x, old.y, old.width, old.height, old.rotation)
            == (new.x, new.y, new.width, new.height, new.rotation)
    });
    let properties = child(element, "spPr").or_else(|| child(element, "grpSpPr"));
    let transform = properties
        .and_then(|properties| child(properties, "xfrm"))
        .or_else(|| child(element, "xfrm"));
    let mut frame = None;
    if !same_frame {
        match transform {
            Some(transform) => edits.push((transform.range(), moved_frame(transform, new))),
            None => frame = Some(frame_xml(new, read::span_of(element).as_ref())),
        }
    }
    let mut fill = None;
    if old.is_none_or(|old| old.fill != new.fill)
        && let Some(properties) = properties
        && let Some(color) = &new.fill
    {
        let held = properties
            .children()
            .find(|child| child.is_element() && FILLS.contains(&child.tag_name().name()));
        match held {
            Some(held) => edits.push((held.range(), fill_xml(color))),
            None => fill = Some(fill_xml(color)),
        }
    }
    if let Some(properties) = properties {
        edits.extend(added_properties(properties, frame, fill));
    }
    if old.is_none_or(|old| old.text != new.text)
        && let (Some(body), Some(tree)) = (child(element, "txBody"), &new.text)
    {
        let paragraphs: Vec<Xml<'_, '_>> = children(body, "p").collect();
        let replaced = out.paragraphs(tree)?;
        if let (Some(first), Some(last)) = (paragraphs.first(), paragraphs.last()) {
            edits.push((first.range().start..last.range().end, replaced));
        } else {
            edits.push(appended(body, replaced));
        }
    }
    Ok(())
}

fn patch_slide(
    out: &mut Out<'_>,
    xml: &str,
    slide: &Slide,
    on_disk: &Slide,
) -> Result<Option<String>, String> {
    let parsed = Document::parse(xml).map_err(|error| error.to_string())?;
    out.namespaces = namespaces_of(parsed.root_element());
    let tree = parsed
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "spTree")
        .ok_or("the slide has no shapes")?;
    let mut edits = Vec::new();
    let elements: HashMap<String, Xml<'_, '_>> = tree
        .children()
        .filter(Xml::is_element)
        .filter_map(|element| Some((shape_id(element)?, element)))
        .collect();
    for old in &on_disk.shapes {
        let Some(element) = elements.get(&old.id) else {
            continue;
        };
        match slide.shapes.iter().find(|shape| shape.id == old.id) {
            Some(new) if new == old => {}
            Some(new) => patch_shape(out, *element, Some(old), new, &mut edits)?,
            None => edits.push((element.range(), String::new())),
        }
    }
    let mut added = String::new();
    for shape in &slide.shapes {
        if !elements.contains_key(&shape.id) {
            added.push_str(&shape_xml(out, slide, shape)?);
        }
    }
    if !added.is_empty() {
        edits.push(appended(tree, added));
    }
    if edits.is_empty() {
        return Ok(None);
    }
    Ok(Some(spliced(xml, edits)))
}

fn shape_xml(out: &Out<'_>, slide: &Slide, shape: &Shape) -> Result<String, String> {
    let Some(source) = &shape.source else {
        return new_shape_xml(out, shape);
    };
    let piece = out.pieces.xml(source)?;
    let parsed = Document::parse(piece).map_err(|error| error.to_string())?;
    let held = slide.sources.get(source).map(|sourced| Shape {
        x: sourced.frame.x,
        y: sourced.frame.y,
        width: sourced.frame.width,
        height: sourced.frame.height,
        rotation: sourced.frame.rotation,
        fill: sourced.fill.clone(),
        text: None,
        ..shape.clone()
    });
    let mut edits = Vec::new();
    patch_shape(out, parsed.root_element(), held.as_ref(), shape, &mut edits)?;
    Ok(spliced(piece, edits))
}

fn new_slide_xml(out: &Out<'_>, slide: &Slide) -> Result<String, String> {
    let mut shapes = String::new();
    for shape in &slide.shapes {
        shapes.push_str(&shape_xml(out, slide, shape)?);
    }
    Ok(slide_xml(&shapes))
}

fn slide_list(
    model: &Model,
    out: &Out<'_>,
    on_disk: &Model,
    package: &mut Edits<'_>,
) -> Result<(), String> {
    let ids = |model: &Model| -> Vec<String> {
        model.slides.iter().map(|slide| slide.id.clone()).collect()
    };
    if ids(model) == ids(on_disk) {
        return Ok(());
    }
    let xml = package.text(PRESENTATION)?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = child(parsed.root_element(), "sldIdLst").ok_or("the slide list is missing")?;
    let mut entries: HashMap<&str, Xml<'_, '_>> = children(list, "sldId")
        .filter_map(|entry| Some((read::slide_id(entry)?, entry)))
        .collect();
    let relations = package.package.relations(PRESENTATION);
    let layout = on_disk
        .slides
        .first()
        .and_then(|slide| slide.part.as_ref())
        .and_then(|part| {
            let links = package.package.relations(part);
            Some(read::linked_part(&links, read::LAYOUT_KIND)?.to_owned())
        });
    let mut number = 0;
    let mut list_xml = String::new();
    for slide in &model.slides {
        if let Some(entry) = entries.remove(slide.id.as_str()) {
            list_xml.push_str(xml_of(entry));
            continue;
        }
        let (id, part) = loop {
            number += 1;
            let id = format!("rId{number}");
            let part = format!("ppt/slides/slide{number}.xml");
            let links = format!("ppt/slides/_rels/slide{number}.xml.rels");
            let there = package.package.has(&part) || package.package.has(&links);
            if !there && !relations.contains_key(&id) {
                break (id, part);
            }
        };
        package.add(&part, new_slide_xml(out, slide)?, SLIDE_TYPE);
        if let Some(layout) = &layout {
            package.relate(&part, "rId1", related(read::LAYOUT_KIND, layout));
        }
        package.relate(PRESENTATION, &id, related("slide", &part));
        let _ = write!(
            list_xml,
            r#"<p:sldId xmlns:p="{MAIN}" xmlns:r="{RELATIONSHIPS}" id="{}" r:id="{id}"/>"#,
            escape(&slide.id)
        );
    }
    for old in &on_disk.slides {
        if let Some(entry) = entries.get(old.id.as_str())
            && let Some(part) = &old.part
        {
            let id = relation_id(*entry, "id").ok_or("a slide has no relationship")?;
            package.unrelate(PRESENTATION, id);
            package.remove(part);
        }
    }
    let mut edits: Vec<Edit> = children(list, "sldId")
        .map(|entry| (entry.range(), String::new()))
        .collect();
    edits.push(appended(list, list_xml));
    package.put(PRESENTATION, spliced(&xml, edits));
    Ok(())
}

fn related(kind: &str, target: &str) -> Relation {
    Relation {
        kind: format!("{RELATIONSHIPS}/{kind}"),
        target: target.to_owned(),
        external: false,
    }
}

fn write_parts(model: &Model, file: &[u8], assets: &Assets) -> Result<Option<Vec<u8>>, String> {
    let mut read_assets = assets.clone();
    let on_disk = read::read(file, &mut read_assets).map_err(|Unreadable(problem)| problem)?;
    let mut package = Edits::open(file).map_err(|error| error.to_string())?;
    let mut out = Out {
        pieces: &model.pieces,
        namespaces: format!(r#" xmlns:a="{DRAWING}" xmlns:r="{RELATIONSHIPS}" xmlns:p="{MAIN}""#),
    };
    for old in &on_disk.slides {
        if let Some(new) = model.slide(&old.id).filter(|new| new.shapes != old.shapes)
            && let Some(part) = &old.part
            && let Some(patched) = patch_slide(&mut out, &package.text(part)?, new, old)?
        {
            package.put(part, patched);
        }
    }
    slide_list(model, &out, &on_disk, &mut package)?;
    package.finish()
}

pub(crate) fn write(model: &Model, file: &[u8], assets: &Assets) -> Result<Vec<u8>, Unwritable> {
    let written = write_parts(model, file, assets).map_err(failed)?;
    Ok(written.unwrap_or_else(|| file.to_vec()))
}

#[cfg(test)]
pub(crate) fn frame_in(xml: &str, shape: &str) -> Option<read::Frame> {
    let parsed = Document::parse(xml).ok()?;
    let element = parsed.descendants().find(|node| {
        node.is_element()
            && node.tag_name().name() == "sp"
            && shape_id(*node).as_deref() == Some(shape)
    })?;
    read::frame_of(child(element, "spPr"))
}
