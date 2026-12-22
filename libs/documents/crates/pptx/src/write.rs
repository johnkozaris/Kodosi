use std::{
    collections::{HashMap, HashSet},
    fmt::Write as _,
};

use document::{Assets, Unreadable, Unwritable};
use package::{
    PACKAGE_RELATIONSHIPS, Package, Parts, RELATIONSHIPS, escape, namespaces_of, relation_id,
    rewrite, spliced,
};
use roxmltree::{Document, Node as Xml};
use serde_json::Value;
use text::{Mark, Node};

use crate::{
    blank::{DRAWING, MAIN, SLIDE_TYPE, layout_link, slide_xml},
    model::{Model, Shape, Slide, schema},
    read::{self, PRESENTATION, RunLook, local, name_end, run_look},
};

const PRESENTATION_RELATIONS: &str = "ppt/_rels/presentation.xml.rels";
const CONTENT_TYPES: &str = "[Content_Types].xml";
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

fn look_of(marks: &[Mark]) -> RunLook {
    let style = schema().mark_in("textStyle", marks);
    let value = |name: &str| {
        style
            .and_then(|mark| mark.text_attr(name))
            .map(str::to_owned)
    };
    RunLook {
        bold: schema().mark_in("bold", marks).is_some(),
        italic: schema().mark_in("italic", marks).is_some(),
        underline: schema().mark_in("underline", marks).is_some(),
        color: value("color"),
        size: value("size"),
        font: value("font"),
    }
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

fn with_piece<T>(
    xml: &str,
    namespaces: &str,
    read: impl FnOnce(Xml<'_, '_>) -> T,
) -> Result<T, String> {
    let wrapped = format!("<piece{namespaces}>{xml}</piece>");
    let parsed = Document::parse(&wrapped).map_err(|error| error.to_string())?;
    let piece = parsed
        .root_element()
        .first_element_child()
        .ok_or("an empty piece")?;
    Ok(read(piece))
}

struct Out<'m> {
    raws: &'m HashMap<String, String>,
    namespaces: String,
}

impl Out<'_> {
    fn raw(&self, name: &str) -> Result<&str, String> {
        self.raws
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("the piece {name} is missing"))
    }

    fn run_props(&self, marks: &[Mark]) -> Result<String, String> {
        let wanted = look_of(marks);
        let raw = match schema()
            .mark_in("run", marks)
            .and_then(|mark| mark.text_attr("props"))
        {
            Some(name) => self.raw(name)?.to_owned(),
            None => String::new(),
        };
        if raw.is_empty() {
            return Ok(new_run_props(&wanted, "a:rPr", ""));
        }
        with_piece(&raw, &self.namespaces, |properties| {
            if run_look(properties) == wanted {
                return raw.clone();
            }
            let attributes: String = properties
                .attributes()
                .filter(|attribute| !matches!(attribute.name(), "b" | "i" | "u" | "sz"))
                .fold(String::new(), |mut text, attribute| {
                    let _ = write!(
                        text,
                        r#" {}="{}""#,
                        attribute.name(),
                        escape(attribute.value())
                    );
                    text
                });
            let start = properties.range().start;
            let kept: String = properties
                .children()
                .filter(Xml::is_element)
                .filter(|child| !matches!(child.tag_name().name(), "solidFill" | "latin"))
                .map(|child| raw[child.range().start - start..child.range().end - start].to_owned())
                .collect();
            new_run_props(&wanted, "a:rPr", &format!("{attributes}\u{0}{kept}"))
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
                xml.push_str(self.raw(name)?);
            }
        }
        if let Some(end) = attrs.get("end").and_then(Value::as_str) {
            xml.push_str(self.raw(end)?);
        }
        xml.push_str("</a:p>");
        Ok(xml)
    }

    fn paragraph_props(&self, paragraph: &Node) -> Result<String, String> {
        let attrs = paragraph.attrs();
        let align = attrs.get("align").and_then(Value::as_str);
        let level = attrs.get("level").and_then(Value::as_u64).unwrap_or(0);
        let Some(name) = attrs.get("props").and_then(Value::as_str) else {
            if align.is_none() && level == 0 {
                return Ok(String::new());
            }
            let mut xml = String::from("<a:pPr");
            if level > 0 {
                let _ = write!(xml, r#" lvl="{level}""#);
            }
            if let Some(align) = align {
                let _ = write!(xml, r#" algn="{}""#, escape(align));
            }
            xml.push_str("/>");
            return Ok(xml);
        };
        let raw = self.raw(name)?.to_owned();
        with_piece(&raw, &self.namespaces, |properties| {
            let same = properties.attribute("algn") == align
                && properties
                    .attribute("lvl")
                    .and_then(|level| level.parse::<u64>().ok())
                    .unwrap_or(0)
                    == level;
            if same {
                return raw.clone();
            }
            let mut xml = String::from("<a:pPr");
            for attribute in properties
                .attributes()
                .filter(|attribute| !matches!(attribute.name(), "algn" | "lvl"))
            {
                let _ = write!(
                    xml,
                    r#" {}="{}""#,
                    attribute.name(),
                    escape(attribute.value())
                );
            }
            if level > 0 {
                let _ = write!(xml, r#" lvl="{level}""#);
            }
            if let Some(align) = align {
                let _ = write!(xml, r#" algn="{}""#, escape(align));
            }
            let start = properties.range().start;
            let inner: String = properties
                .children()
                .filter(Xml::is_element)
                .map(|child| raw[child.range().start - start..child.range().end - start].to_owned())
                .collect();
            let _ = write!(xml, ">{inner}</a:pPr>");
            xml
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

fn new_run_props(look: &RunLook, tag: &str, kept: &str) -> String {
    let (attributes, children) = kept.split_once('\u{0}').unwrap_or((kept, ""));
    let mut xml = format!("<{tag}{attributes}");
    if look.bold {
        xml.push_str(r#" b="1""#);
    }
    if look.italic {
        xml.push_str(r#" i="1""#);
    }
    if look.underline {
        xml.push_str(r#" u="sng""#);
    }
    if let Some(size) = &look.size {
        let _ = write!(xml, r#" sz="{}""#, escape(size));
    }
    let mut inner = String::new();
    if let Some(color) = &look.color {
        inner.push_str(&fill_xml(color));
    }
    if let Some(font) = &look.font {
        let _ = write!(inner, r#"<a:latin typeface="{}"/>"#, escape(font));
    }
    inner.push_str(children);
    if inner.is_empty() {
        if attributes.is_empty() && xml.len() == tag.len() + 1 {
            return String::new();
        }
        xml.push_str("/>");
    } else {
        let _ = write!(xml, ">{inner}</{tag}>");
    }
    xml
}

fn shape_id(element: Xml<'_, '_>) -> Option<String> {
    let names = element
        .children()
        .filter(Xml::is_element)
        .find(|child| child.tag_name().name().starts_with("nv"))?;
    let properties = names
        .descendants()
        .find(|node| node.is_element() && node.tag_name().name() == "cNvPr")?;
    properties.attribute("id").map(str::to_owned)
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

fn moved_frame(xml: &str, transform: Xml<'_, '_>, shape: &Shape) -> String {
    let tag = |element: Xml<'_, '_>| {
        let text = &xml[element.range()];
        name_end(text).map_or("", |end| &text[1..end])
    };
    let named = |name: &str| {
        local(transform, name).map_or_else(|| format!("a:{name}"), |child| tag(child).to_owned())
    };
    let mut frame = format!("<{}", tag(transform));
    for attribute in transform
        .attributes()
        .filter(|attribute| attribute.name() != "rot")
    {
        let _ = write!(
            frame,
            r#" {}="{}""#,
            &xml[attribute.range_qname()],
            escape(attribute.value())
        );
    }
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
    for child in transform
        .children()
        .filter(|child| child.is_element() && !matches!(child.tag_name().name(), "off" | "ext"))
    {
        frame.push_str(&xml[child.range()]);
    }
    let _ = write!(frame, "</{}>", tag(transform));
    frame
}

fn appended(xml: &str, element: Xml<'_, '_>, added: String) -> (std::ops::Range<usize>, String) {
    let range = element.range();
    let text = &xml[range.clone()];
    if let Some(open) = text.strip_suffix("/>") {
        let name = name_end(text).map_or("", |end| &text[1..end]);
        return (range, format!("{open}>{added}</{name}>"));
    }
    let at = range.start + text.rfind("</").unwrap_or(0);
    (at..at, added)
}

fn added_properties(
    xml: &str,
    properties: Xml<'_, '_>,
    frame: Option<String>,
    fill: Option<String>,
) -> Vec<(std::ops::Range<usize>, String)> {
    let Some(first) = properties.first_element_child() else {
        let added: String = frame.into_iter().chain(fill).collect();
        return if added.is_empty() {
            Vec::new()
        } else {
            vec![appended(xml, properties, added)]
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
    xml: &str,
    element: Xml<'_, '_>,
    old: Option<&Shape>,
    new: &Shape,
    edits: &mut Vec<(std::ops::Range<usize>, String)>,
) -> Result<(), String> {
    let same_frame = old.is_some_and(|old| {
        (old.x, old.y, old.width, old.height, old.rotation)
            == (new.x, new.y, new.width, new.height, new.rotation)
    });
    let properties = local(element, "spPr").or_else(|| local(element, "grpSpPr"));
    let transform = properties
        .and_then(|properties| local(properties, "xfrm"))
        .or_else(|| local(element, "xfrm"));
    let mut frame = None;
    if !same_frame {
        match transform {
            Some(transform) => edits.push((transform.range(), moved_frame(xml, transform, new))),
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
        edits.extend(added_properties(xml, properties, frame, fill));
    }
    if old.is_none_or(|old| old.text != new.text)
        && let (Some(body), Some(tree)) = (local(element, "txBody"), &new.text)
    {
        let paragraphs: Vec<Xml<'_, '_>> = body
            .children()
            .filter(|child| child.is_element() && child.tag_name().name() == "p")
            .collect();
        let replaced = out.paragraphs(tree)?;
        if let (Some(first), Some(last)) = (paragraphs.first(), paragraphs.last()) {
            edits.push((first.range().start..last.range().end, replaced));
        } else {
            edits.push(appended(xml, body, replaced));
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
            Some(new) => patch_shape(out, xml, *element, Some(old), new, &mut edits)?,
            None => edits.push((element.range(), String::new())),
        }
    }
    let end = tree.range().start
        + xml[tree.range()]
            .rfind("</")
            .ok_or("the shapes are broken")?;
    for shape in &slide.shapes {
        if !elements.contains_key(&shape.id) {
            edits.push((end..end, shape_xml(out, slide, shape)?));
        }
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
    let piece = out.raw(source)?;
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
    patch_shape(
        out,
        piece,
        parsed.root_element(),
        held.as_ref(),
        shape,
        &mut edits,
    )?;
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
    package: &mut Package<'_>,
    parts: &mut Parts,
) -> Result<(), String> {
    if model
        .slides
        .iter()
        .map(|slide| &slide.id)
        .eq(on_disk.slides.iter().map(|slide| &slide.id))
    {
        return Ok(());
    }
    let xml = package
        .text(PRESENTATION)
        .ok_or("the presentation is missing")?;
    let parsed = Document::parse(&xml).map_err(|error| error.to_string())?;
    let list = local(parsed.root_element(), "sldIdLst").ok_or("the slide list is missing")?;
    let mut entries: HashMap<&str, Xml<'_, '_>> = list
        .children()
        .filter(|node| node.has_tag_name("sldId"))
        .filter_map(|entry| Some((read::slide_id(entry)?, entry)))
        .collect();
    let relations_xml = package
        .text(PRESENTATION_RELATIONS)
        .ok_or("the relationships are missing")?;
    let types_xml = package
        .text(CONTENT_TYPES)
        .ok_or("the content types are missing")?;
    let rels = Document::parse(&relations_xml).map_err(|error| error.to_string())?;
    let types = Document::parse(&types_xml).map_err(|error| error.to_string())?;
    let ids: HashSet<_> = rels
        .root_element()
        .children()
        .filter_map(|node| node.attribute("Id"))
        .collect();
    let layout = on_disk
        .slides
        .first()
        .and_then(|slide| slide.part.as_ref())
        .and_then(|part| {
            let links = package.relations(part);
            let layout = read::linked_part(&links, read::LAYOUT_KIND)?;
            Some(layout_link(&format!("/{layout}")))
        });
    let mut next = 0;
    let mut list_xml = String::new();
    let mut added_relations = String::new();
    let mut added_types = String::new();
    for slide in &model.slides {
        if let Some(entry) = entries.remove(slide.id.as_str()) {
            list_xml.push_str(&xml[entry.range()]);
            continue;
        }
        let number = slide
            .id
            .parse::<u64>()
            .map_err(|_| "a slide id is not a number")?;
        let (relation, name, part, links) = loop {
            next += 1;
            let relation = format!("rId{next}");
            let name = format!("slide{next}.xml");
            let part = format!("ppt/slides/{name}");
            let links = format!("ppt/slides/_rels/{name}.rels");
            if !ids.contains(relation.as_str()) && !package.has(&part) && !package.has(&links) {
                break (relation, name, part, links);
            }
        };
        parts.insert(part.clone(), Some(new_slide_xml(out, slide)?.into_bytes()));
        if let Some(layout) = &layout {
            parts.insert(links, Some(layout.as_bytes().to_vec()));
        }
        let _ = write!(
            list_xml,
            r#"<p:sldId xmlns:p="{MAIN}" xmlns:r="{RELATIONSHIPS}" id="{number}" r:id="{relation}"/>"#
        );
        let _ = write!(
            added_relations,
            r#"<Relationship xmlns="{PACKAGE_RELATIONSHIPS}" Id="{relation}" Type="{RELATIONSHIPS}/slide" Target="slides/{name}"/>"#
        );
        let _ = write!(
            added_types,
            r#"<Override xmlns="http://schemas.openxmlformats.org/package/2006/content-types" PartName="/{part}" ContentType="{SLIDE_TYPE}"/>"#
        );
    }
    let mut removed = HashSet::new();
    for old in &on_disk.slides {
        if let Some(entry) = entries.get(old.id.as_str())
            && let Some(part) = &old.part
        {
            removed.insert(relation_id(*entry, "id").ok_or("a slide has no relationship")?);
            let links = part.rsplit_once('/').map_or_else(
                || format!("_rels/{part}.rels"),
                |(folder, file)| format!("{folder}/_rels/{file}.rels"),
            );
            parts.insert(links, None);
            parts.insert(part.clone(), None);
        }
    }
    if !removed.is_empty() || !added_relations.is_empty() {
        let rels = catalog(
            rels.root_element(),
            "Relationship",
            added_relations,
            |node| node.attribute("Id").is_some_and(|id| removed.contains(id)),
        )?;
        let types = catalog(types.root_element(), "Override", added_types, |node| {
            node.attribute("PartName")
                .and_then(|part| part.strip_prefix('/'))
                .is_some_and(|part| parts.get(part).is_some_and(Option::is_none))
        })?;
        parts.insert(PRESENTATION_RELATIONS.to_owned(), Some(rels.into_bytes()));
        parts.insert(CONTENT_TYPES.to_owned(), Some(types.into_bytes()));
    }
    let presentation = catalog(list, "sldId", list_xml, |_| true)?;
    parts.insert(PRESENTATION.to_owned(), Some(presentation.into_bytes()));
    Ok(())
}

fn catalog(
    root: Xml<'_, '_>,
    name: &str,
    added: String,
    remove: impl Fn(Xml<'_, '_>) -> bool,
) -> Result<String, String> {
    let xml = root.document().input_text();
    let namespace = root
        .tag_name()
        .namespace()
        .ok_or("the part has no namespace")?;
    let mut edits: Vec<_> = root
        .children()
        .filter(|node| node.has_tag_name((namespace, name)) && remove(*node))
        .map(|node| (node.range(), String::new()))
        .collect();
    let end = root
        .last_child()
        .ok_or("the part has no entries")?
        .range()
        .end;
    edits.push((end..end, added));
    Ok(spliced(xml, edits))
}

fn write_parts(model: &Model, file: &[u8], assets: &Assets) -> Result<Option<Vec<u8>>, String> {
    let mut read_assets = assets.clone();
    let on_disk = read::read(file, &mut read_assets).map_err(|Unreadable(problem)| problem)?;
    let mut package = Package::open(file).map_err(|error| error.to_string())?;
    let mut parts = Parts::new();
    let mut out = Out {
        raws: &model.raws,
        namespaces: format!(r#" xmlns:a="{DRAWING}" xmlns:r="{RELATIONSHIPS}" xmlns:p="{MAIN}""#),
    };
    for old in &on_disk.slides {
        let Some(new) = model.slide(&old.id) else {
            continue;
        };
        if new.shapes == old.shapes {
            continue;
        }
        let Some(part) = &old.part else {
            continue;
        };
        let xml = package.text(part).ok_or("a slide is missing")?;
        if let Some(patched) = patch_slide(&mut out, &xml, new, old)? {
            parts.insert(part.clone(), Some(patched.into_bytes()));
        }
    }
    slide_list(model, &out, &on_disk, &mut package, &mut parts)?;
    if parts.is_empty() {
        return Ok(None);
    }
    rewrite(file, &parts)
        .map(Some)
        .map_err(|error| error.to_string())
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
    read::frame_of(local(element, "spPr"))
}
