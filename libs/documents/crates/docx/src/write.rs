mod look;
mod table;

use std::{collections::HashMap, fmt::Write as _};

use document::{Assets, Hash, Unwritable, hash_from_hex, hex};
pub(crate) use look::look_properties;
use look::{
    PARAGRAPH_ORDER, RUN_ORDER, add_mark_props, add_paragraph_look, add_run_look, mark_props, rank,
    with_attributes, wrapped,
};
use package::{
    Edits, RELATIONSHIPS, Relation, Xml, escape, namespaces_of, read_piece, tag_name, xml_of,
};
use serde_json::Value;
use text::{Mark, Node, RunLook};

use crate::{
    model::{Model, schema},
    read::{
        MAIN_PART, ParagraphLook, address_of, is_word, paragraph_look, picture_relation, run_look,
        word_attribute, word_child,
    },
};

const HYPERLINK_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const IMAGE_KIND: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const FIRST_CHANGE_ID: u32 = 90_000;
const EMU_PER_PIXEL: f64 = 9525.0;
const TEXT_WIDTH: u64 = 9026;

fn failed(error: impl std::fmt::Display) -> Unwritable {
    Unwritable(error.to_string())
}

struct Out<'m> {
    model: &'m Model,
    assets: &'m Assets,
    edits: Edits<'m>,
    namespaces: String,
    relations: HashMap<String, Relation>,
    text_width: u64,
    next_change: u32,
    next_picture: u32,
}

fn text_width_of(section: Xml<'_, '_>) -> u64 {
    let twips = |name: &str, attribute: &str| {
        word_child(section, name)
            .and_then(|node| word_attribute(node, attribute))
            .and_then(|value| value.parse::<u64>().ok())
    };
    let page = twips("pgSz", "w").unwrap_or(TEXT_WIDTH + 2880);
    let margins = twips("pgMar", "left").unwrap_or(1440) + twips("pgMar", "right").unwrap_or(1440);
    page.checked_sub(margins)
        .filter(|width| *width > 0)
        .unwrap_or(TEXT_WIDTH)
}

pub(crate) fn write(model: &Model, file: &[u8], assets: &Assets) -> Result<Vec<u8>, Unwritable> {
    let mut edits = Edits::open(file).map_err(failed)?;
    let xml = edits.text(MAIN_PART).map_err(failed)?;
    let parsed = roxmltree::Document::parse(&xml).map_err(failed)?;
    let root = parsed.root_element();
    let body = word_child(root, "body")
        .ok_or_else(|| Unwritable("the document has no body".to_owned()))?;
    let section = body.children().rfind(|child| is_word(*child, "sectPr"));
    let relations = edits.package.relations(MAIN_PART);
    let mut out = Out {
        model,
        assets,
        edits,
        namespaces: namespaces_of(body),
        relations,
        text_width: section.map_or(TEXT_WIDTH, text_width_of),
        next_change: FIRST_CHANGE_ID,
        next_picture: 1,
    };
    let mut blocks = String::with_capacity(xml.len());
    for block in model.doc.content().children() {
        blocks.push_str(&out.block(block).map_err(failed)?);
    }
    let range = body.range();
    let raw = &xml[range.clone()];
    let (open, tail) = if let Some(tag) = raw.strip_suffix("/>") {
        let _ = write!(blocks, "</{}>", tag_name(body));
        (range.start + tag.len(), range.end)
    } else {
        let close = range.start
            + raw
                .rfind("</")
                .ok_or_else(|| failed("the body is not closed"))?;
        let start = body
            .first_child()
            .map_or(close, |child| child.range().start);
        (
            start - 1,
            section.map_or(close, |child| child.range().start),
        )
    };
    // Generated runs use w:, even in a document that uses a default or another prefix.
    let namespace = match body.lookup_namespace_uri(Some("w")) {
        None => format!(
            r#" xmlns:w="{}""#,
            body.tag_name().namespace().unwrap_or_default()
        ),
        known if known == body.tag_name().namespace() => String::new(),
        _ => {
            return Err(failed(
                "the document reserves the Word prefix for another namespace",
            ));
        }
    };
    let new_xml = format!("{}{namespace}>{blocks}{}", &xml[..open], &xml[tail..]);
    if new_xml == xml {
        return Ok(file.to_vec());
    }
    out.edits.put(MAIN_PART, new_xml);
    let written = out.edits.finish().map_err(failed)?;
    Ok(written.unwrap_or_else(|| file.to_vec()))
}

fn text_attr<'n>(node: &'n Node, name: &str) -> Option<&'n str> {
    node.attrs().get(name).and_then(Value::as_str)
}

#[derive(PartialEq, Eq, Clone)]
struct Wrappers {
    link: Option<Mark>,
    insertion: Option<Mark>,
    deletion: Option<Mark>,
}

impl Wrappers {
    fn of(node: &Node) -> Self {
        Self {
            link: schema().mark_in("link", node.marks()).cloned(),
            insertion: schema().mark_in("insertion", node.marks()).cloned(),
            deletion: schema().mark_in("deletion", node.marks()).cloned(),
        }
    }
}

impl Out<'_> {
    /// The piece that an attribute names.
    fn piece(&self, node: &Node, attribute: &str) -> Result<&str, String> {
        self.model
            .pieces
            .xml(text_attr(node, attribute).unwrap_or_default())
    }

    fn block(&mut self, node: &Node) -> Result<String, String> {
        if let Some(id) = text_attr(node, "id")
            && let Some(source) = self.model.sources.get(id)
            && source.node == *node
        {
            return Ok(source.xml.clone());
        }
        match schema().node_name(node.kind()) {
            "paragraph" => self.paragraph(node),
            "table" => self.table(node),
            "opaque" => self.piece(node, "raw").map(str::to_owned),
            other => Err(format!("{other} cannot stand as a block")),
        }
    }

    fn parse_piece<T>(&self, xml: &str, read: impl FnOnce(Xml<'_, '_>) -> T) -> Result<T, String> {
        read_piece(xml, &self.namespaces, |pieces| {
            pieces.first_element_child().map(read)
        })?
        .ok_or_else(|| "an empty piece".to_owned())
    }

    fn paragraph_props(&mut self, node: &Node) -> Result<String, String> {
        let raw = match text_attr(node, "props") {
            Some(_) => self.piece(node, "props")?.to_owned(),
            None => String::new(),
        };
        let wanted = |name: &str| text_attr(node, name).map(str::to_owned);
        let change = |name: &str| node.attrs().get(name).cloned().unwrap_or_default();
        let wanted = ParagraphLook {
            style: wanted("style"),
            align: wanted("align"),
            list: wanted("numId"),
            level: wanted("ilvl"),
            line: wanted("line"),
            indent: wanted("indent"),
            inserted: change("inserted"),
            deleted: change("deleted"),
        };
        let changes = self.mark_changes(&wanted);
        if raw.is_empty() {
            let mut children = Vec::new();
            add_paragraph_look(&wanted, &mut children);
            add_mark_props(&changes, &mut children);
            return Ok(wrapped("pPr", children));
        }
        self.parse_piece(&raw, |properties| {
            let current = paragraph_look(properties);
            if current == wanted {
                return raw.clone();
            }
            let mut marked =
                (&current.inserted, &current.deleted) == (&wanted.inserted, &wanted.deleted);
            let mut missing = wanted;
            let mut children = Vec::new();
            for child in properties.children().filter(Xml::is_element) {
                if ["pStyle", "jc", "numPr"]
                    .iter()
                    .any(|name| is_word(child, name))
                {
                    continue;
                }
                let xml = xml_of(child);
                let kept = if is_word(child, "spacing") {
                    let line = missing.line.take();
                    if current.line == line {
                        Some(xml.to_owned())
                    } else {
                        let line = line.as_deref().map_or_else(Vec::new, |line| {
                            vec![("line", line), ("lineRule", "auto")]
                        });
                        with_attributes(child, &["line", "lineRule"], &line)
                    }
                } else if is_word(child, "ind") {
                    let indent = missing.indent.take();
                    if current.indent == indent {
                        Some(xml.to_owned())
                    } else {
                        let side = if word_attribute(child, "start").is_some() {
                            "start"
                        } else {
                            "left"
                        };
                        let indent = indent
                            .as_deref()
                            .map_or_else(Vec::new, |indent| vec![(side, indent)]);
                        let gone = ["start", "left", "startChars", "leftChars"];
                        with_attributes(child, &gone, &indent)
                    }
                } else if is_word(child, "rPr") && !marked {
                    marked = true;
                    mark_props(child, &changes)
                } else {
                    Some(xml.to_owned())
                };
                if let Some(xml) = kept {
                    children.push((rank(PARAGRAPH_ORDER, child.tag_name().name()), xml));
                }
            }
            add_paragraph_look(&missing, &mut children);
            if !marked {
                add_mark_props(&changes, &mut children);
            }
            wrapped("pPr", children)
        })
    }

    fn mark_changes(&mut self, look: &ParagraphLook) -> String {
        let mut xml = String::new();
        for (tag, change) in [("ins", &look.inserted), ("del", &look.deleted)] {
            if change.is_object() {
                let text =
                    |name: &str| change.get(name).and_then(Value::as_str).unwrap_or_default();
                let attributes = self.change_attributes(text("author"), text("date"));
                let _ = write!(xml, "<w:{tag}{attributes}/>");
            }
        }
        xml
    }

    fn paragraph(&mut self, node: &Node) -> Result<String, String> {
        let mut xml = format!("<w:p>{}", self.paragraph_props(node)?);
        let children = node.content().children();
        let mut index = 0;
        while index < children.len() {
            let wrappers = Wrappers::of(&children[index]);
            let end = children[index..]
                .iter()
                .position(|child| Wrappers::of(child) != wrappers)
                .map_or(children.len(), |offset| index + offset);
            xml.push_str(&self.wrapped_runs(&children[index..end], &wrappers)?);
            index = end;
        }
        xml.push_str("</w:p>");
        Ok(xml)
    }

    fn wrapped_runs(&mut self, nodes: &[Node], wrappers: &Wrappers) -> Result<String, String> {
        let deleted = wrappers.deletion.is_some();
        let mut runs = String::new();
        for node in nodes {
            runs.push_str(&self.inline(node, deleted)?);
        }
        if let Some(link) = &wrappers.link {
            let open = self.link_open(link)?;
            runs = format!("{open}{runs}</w:hyperlink>");
        }
        if let Some(deletion) = &wrappers.deletion {
            let open = self.change_open("del", deletion);
            runs = format!("{open}{runs}</w:del>");
        }
        if let Some(insertion) = &wrappers.insertion {
            let open = self.change_open("ins", insertion);
            runs = format!("{open}{runs}</w:ins>");
        }
        Ok(runs)
    }

    fn change_open(&mut self, tag: &str, mark: &Mark) -> String {
        let attributes = self.change_attributes(
            mark.text_attr("author").unwrap_or_default(),
            mark.text_attr("date").unwrap_or_default(),
        );
        format!("<w:{tag}{attributes}>")
    }

    fn change_attributes(&mut self, author: &str, date: &str) -> String {
        let id = self.next_change;
        self.next_change += 1;
        let mut attributes = format!(r#" w:id="{id}" w:author="{}""#, escape(author));
        if !date.is_empty() {
            let _ = write!(attributes, r#" w:date="{}""#, escape(date));
        }
        attributes
    }

    fn link_open(&mut self, link: &Mark) -> Result<String, String> {
        let href = link.text_attr("href").unwrap_or_default();
        let known = link
            .text_attr("relation")
            .and_then(|id| Some((id.to_owned(), self.relations.get(id)?.clone())))
            .filter(|(_, relation)| relation.external && relation.kind.ends_with("/hyperlink"));
        if let Some((id, relation)) = known {
            let more = match link.text_attr("raw") {
                Some(raw) => self.model.pieces.xml(raw)?,
                None => "",
            };
            let own = format!(r#"<w:hyperlink xmlns:r="{RELATIONSHIPS}" r:id="{id}"{more}"#);
            let stays = self.parse_piece(&format!("{own}/>"), |link| {
                address_of(&relation.target, link) == href
            })?;
            if stays {
                return Ok(format!("{own}>"));
            }
        }
        let id = self.relation_to(Relation {
            kind: HYPERLINK_KIND.to_owned(),
            target: href.to_owned(),
            external: true,
        });
        Ok(format!(
            r#"<w:hyperlink xmlns:r="{RELATIONSHIPS}" r:id="{}">"#,
            escape(&id)
        ))
    }

    fn relation_to(&mut self, relation: Relation) -> String {
        let known = self
            .relations
            .iter()
            .filter(|(_, known)| **known == relation)
            .map(|(id, _)| id)
            .min();
        if let Some(id) = known {
            return id.clone();
        }
        let free = |id: &String| !self.relations.contains_key(id);
        let id = (1..)
            .map(|number| format!("rIdDoc{number}"))
            .find(free)
            .unwrap_or_default();
        self.edits.relate(MAIN_PART, &id, relation.clone());
        self.relations.insert(id.clone(), relation);
        id
    }

    fn inline(&mut self, node: &Node, deleted: bool) -> Result<String, String> {
        if let Some(text) = node.text_of() {
            return self.text_run(&text, node.marks(), deleted);
        }
        match schema().node_name(node.kind()) {
            "hardBreak" => Ok(format!(
                "<w:r>{}<w:br/></w:r>",
                self.run_props(node.marks())?
            )),
            "pageBreak" => Ok(format!(
                r#"<w:r>{}<w:br w:type="page"/></w:r>"#,
                self.run_props(node.marks())?
            )),
            "tab" => Ok(format!(
                "<w:r>{}<w:tab/></w:r>",
                self.run_props(node.marks())?
            )),
            "inlineOpaque" => self.piece(node, "raw").map(str::to_owned),
            "image" if self.shows(node)? => self.piece(node, "raw").map(str::to_owned),
            "image" => self.new_image(node),
            other => Err(format!("{other} cannot stand in a paragraph")),
        }
    }

    fn text_run(&self, text: &str, marks: &[Mark], deleted: bool) -> Result<String, String> {
        let tag = if deleted { "w:delText" } else { "w:t" };
        let mut inner = String::with_capacity(text.len() + 32);
        let mut piece = String::new();
        let flush = |piece: &mut String, inner: &mut String| {
            if !piece.is_empty() {
                let _ = write!(
                    inner,
                    r#"<{tag} xml:space="preserve">{}</{tag}>"#,
                    escape(piece)
                );
                piece.clear();
            }
        };
        for letter in text.chars() {
            match letter {
                '\t' => {
                    flush(&mut piece, &mut inner);
                    inner.push_str("<w:tab/>");
                }
                '\n' => {
                    flush(&mut piece, &mut inner);
                    inner.push_str("<w:br/>");
                }
                letter => piece.push(letter),
            }
        }
        flush(&mut piece, &mut inner);
        Ok(format!("<w:r>{}{inner}</w:r>", self.run_props(marks)?))
    }

    fn run_props(&self, marks: &[Mark]) -> Result<String, String> {
        let wanted = RunLook::of(schema(), marks);
        let raw = match schema()
            .mark_in("run", marks)
            .and_then(|mark| mark.text_attr("props"))
        {
            Some(name) => self.model.pieces.xml(name)?.to_owned(),
            None => String::new(),
        };
        if raw.is_empty() {
            let mut children = Vec::new();
            add_run_look(&wanted, &mut children);
            return Ok(wrapped("rPr", children));
        }
        self.parse_piece(&raw, |properties| {
            if run_look(properties) == wanted {
                return raw.clone();
            }
            let managed = [
                "b",
                "i",
                "u",
                "strike",
                "vertAlign",
                "color",
                "sz",
                "highlight",
            ];
            let keep_fonts = run_look(properties).font == wanted.font;
            let mut children: Vec<(usize, String)> = properties
                .children()
                .filter(Xml::is_element)
                .filter(|child| {
                    let fonts = is_word(*child, "rFonts");
                    (!fonts || keep_fonts) && !managed.iter().any(|name| is_word(*child, name))
                })
                .map(|child| {
                    let name = child.tag_name().name();
                    (rank(RUN_ORDER, name), xml_of(child).to_owned())
                })
                .collect();
            let mut look = wanted.clone();
            if keep_fonts {
                look.font = None;
            }
            add_run_look(&look, &mut children);
            wrapped("rPr", children)
        })
    }

    /// Whether the piece of a picture still shows it. Another program can give its relation to another one.
    fn shows(&mut self, node: &Node) -> Result<bool, String> {
        if text_attr(node, "raw").is_none() {
            return Ok(false);
        }
        let asset = text_attr(node, "asset").unwrap_or_default();
        let Some((hash, _)) = new_picture(self.assets, asset) else {
            return Ok(true);
        };
        let relation = self.parse_piece(self.piece(node, "raw")?, |run| {
            picture_relation(run).and_then(|id| self.relations.get(id))
        })?;
        let there = relation.and_then(|relation| self.edits.package.bytes(&relation.target));
        Ok(there.as_deref() == self.assets.get(&hash).map(|bytes| &**bytes))
    }

    fn new_image(&mut self, node: &Node) -> Result<String, String> {
        let asset = text_attr(node, "asset").ok_or("an image has no asset")?;
        let (hash, extension) = new_picture(self.assets, asset)
            .ok_or_else(|| format!("the asset {asset} is no picture that can go in"))?;
        let number = |name: &str| {
            node.attrs()
                .get(name)
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        };
        let part = format!("word/media/{}.{extension}", hex(&hash[..8]));
        let bytes = self.assets.get(&hash).ok_or("an asset is missing")?;
        self.edits.add_picture(&part, bytes, extension);
        let id = self.relation_to(Relation {
            kind: IMAGE_KIND.to_owned(),
            target: part,
            external: false,
        });
        let picture = self.next_picture;
        self.next_picture += 1;
        Ok(picture_run(
            &id,
            picture,
            number("width") * EMU_PER_PIXEL,
            number("height") * EMU_PER_PIXEL,
        ))
    }
}

pub(crate) const PICTURES: [(&[u8], &str); 3] = [
    (&[0x89, b'P', b'N', b'G'], "png"),
    (&[0xff, 0xd8, 0xff], "jpeg"),
    (b"GIF8", "gif"),
];

fn picture_extension(bytes: &[u8]) -> Option<&'static str> {
    PICTURES
        .iter()
        .find(|(start, _)| bytes.starts_with(start))
        .map(|(_, extension)| *extension)
}

fn picture_run(relation: &str, picture: u32, width: f64, height: f64) -> String {
    format!(
        concat!(
            r#"<w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0">"#,
            r#"<wp:extent cx="{width:.0}" cy="{height:.0}"/><wp:docPr id="{id}" name="Picture {id}"/>"#,
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            r#"<pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{id}" name="Picture {id}"/><pic:cNvPicPr/></pic:nvPicPr>"#,
            r#"<pic:blipFill><a:blip xmlns:r="{relationship}" r:embed="{relation}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>"#,
            r#"<pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width:.0}" cy="{height:.0}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr>"#,
            r#"</pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#,
        ),
        width = width,
        height = height,
        id = 9000 + picture,
        relationship = RELATIONSHIPS,
        relation = relation,
    )
}

pub(crate) fn new_picture(assets: &Assets, asset: &str) -> Option<(Hash, &'static str)> {
    let hash = hash_from_hex(asset)?;
    let extension = picture_extension(assets.get(&hash)?)?;
    Some((hash, extension))
}
