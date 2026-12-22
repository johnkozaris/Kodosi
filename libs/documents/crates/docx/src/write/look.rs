use std::fmt::Write as _;

use package::{Xml, attributes_but, escape, tag_name, xml_of};
use text::RunLook;

use crate::read::{ParagraphLook, is_word};

// The schema of a Word file asks for the properties in this order.
pub(super) const RUN_ORDER: &str = "\
    rStyle rFonts b bCs i iCs caps smallCaps strike dstrike outline shadow emboss imprint \
    noProof snapToGrid vanish webHidden color spacing w kern position sz szCs highlight u \
    effect bdr shd fitText vertAlign rtl cs em lang eastAsianLayout specVanish oMath";

pub(super) const PARAGRAPH_ORDER: &str = "\
    pStyle keepNext keepLines pageBreakBefore framePr widowControl numPr suppressLineNumbers \
    pBdr shd tabs suppressAutoHyphens kinsoku wordWrap overflowPunct topLinePunct \
    autoSpaceDE autoSpaceDN bidi adjustRightInd snapToGrid spacing ind contextualSpacing \
    mirrorIndents suppressOverlap jc textDirection textAlignment textboxTightWrap outlineLvl \
    divId cnfStyle rPr sectPr pPrChange";

pub(super) fn rank(order: &str, name: &str) -> usize {
    let place = order.split(' ').position(|known| known == name);
    place.unwrap_or(usize::MAX)
}

/// The element with these Word attributes in place of others, or nothing when it would say nothing.
pub(super) fn with_attributes(
    element: Xml<'_, '_>,
    gone: &[&str],
    added: &[(&str, &str)],
) -> Option<String> {
    let kept = attributes_but(element, gone);
    if kept.is_empty() && added.is_empty() {
        return None;
    }
    let added = added.iter().fold(String::new(), |mut text, (name, value)| {
        let _ = write!(text, r#" w:{name}="{}""#, escape(value));
        text
    });
    Some(format!("<{}{added}{kept}/>", tag_name(element)))
}

pub(crate) fn look_properties(look: &ParagraphLook) -> String {
    let mut children = Vec::new();
    add_paragraph_look(look, &mut children);
    wrapped("pPr", children)
}

pub(super) fn add_paragraph_look(look: &ParagraphLook, children: &mut Vec<(usize, String)>) {
    let mut add = |name: &str, xml: String| children.push((rank(PARAGRAPH_ORDER, name), xml));
    for (name, value) in [("pStyle", &look.style), ("jc", &look.align)] {
        if let Some(value) = value {
            add(name, format!(r#"<w:{name} w:val="{}"/>"#, escape(value)));
        }
    }
    if let Some(list) = &look.list {
        add(
            "numPr",
            format!(
                r#"<w:numPr><w:ilvl w:val="{}"/><w:numId w:val="{}"/></w:numPr>"#,
                escape(look.level.as_deref().unwrap_or("0")),
                escape(list)
            ),
        );
    }
    if let Some(line) = &look.line {
        let line = escape(line);
        add(
            "spacing",
            format!(r#"<w:spacing w:line="{line}" w:lineRule="auto"/>"#),
        );
    }
    if let Some(indent) = &look.indent {
        add("ind", format!(r#"<w:ind w:left="{}"/>"#, escape(indent)));
    }
}

pub(super) fn add_run_look(look: &RunLook, children: &mut Vec<(usize, String)>) {
    let mut add = |name: &str, xml: String| children.push((rank(RUN_ORDER, name), xml));
    if let Some(font) = &look.font {
        let font = escape(font);
        add(
            "rFonts",
            format!(r#"<w:rFonts w:ascii="{font}" w:hAnsi="{font}"/>"#),
        );
    }
    for (name, on) in [
        ("b", look.bold),
        ("i", look.italic),
        ("strike", look.strike),
    ] {
        if on {
            add(name, format!("<w:{name}/>"));
        }
    }
    let raised = look.superscript.then_some("superscript");
    for (name, value) in [
        ("color", look.color.as_deref()),
        ("sz", look.size.as_deref()),
        ("highlight", look.highlight.as_deref()),
        ("u", look.underline.then_some("single")),
        (
            "vertAlign",
            raised.or(look.subscript.then_some("subscript")),
        ),
    ] {
        if let Some(value) = value {
            add(name, format!(r#"<w:{name} w:val="{}"/>"#, escape(value)));
        }
    }
}

pub(super) fn mark_props(properties: Xml<'_, '_>, changes: &str) -> Option<String> {
    let kept: String = properties
        .children()
        .filter(|child| child.is_element() && !is_word(*child, "ins") && !is_word(*child, "del"))
        .map(xml_of)
        .collect();
    let inner = format!("{changes}{kept}");
    (!inner.is_empty()).then(|| format!("<w:rPr>{inner}</w:rPr>"))
}

pub(super) fn add_mark_props(changes: &str, children: &mut Vec<(usize, String)>) {
    if !changes.is_empty() {
        children.push((
            rank(PARAGRAPH_ORDER, "rPr"),
            format!("<w:rPr>{changes}</w:rPr>"),
        ));
    }
}

pub(super) fn wrapped(name: &str, mut children: Vec<(usize, String)>) -> String {
    if children.is_empty() {
        return String::new();
    }
    children.sort_by_key(|(rank, _)| *rank);
    let inner: String = children.into_iter().map(|(_, xml)| xml).collect();
    format!("<w:{name}>{inner}</w:{name}>")
}
