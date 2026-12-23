use std::ops::Range;

use crate::{RELATIONSHIPS, STRICT_RELATIONSHIPS};

pub type Xml<'a, 'input> = roxmltree::Node<'a, 'input>;

/// What goes in place of a stretch of a part.
pub type Edit = (Range<usize>, String);

/// The first child element of this name, whatever its prefix.
pub fn child<'a, 'input>(node: Xml<'a, 'input>, name: &str) -> Option<Xml<'a, 'input>> {
    node.children()
        .find(|child| child.is_element() && child.tag_name().name() == name)
}

pub fn children<'a, 'input: 'a>(
    node: Xml<'a, 'input>,
    name: &'a str,
) -> impl Iterator<Item = Xml<'a, 'input>> {
    node.children()
        .filter(move |child| child.is_element() && child.tag_name().name() == name)
}

/// The element as the file spells it.
pub fn xml_of<'input>(node: Xml<'_, 'input>) -> &'input str {
    &node.document().input_text()[node.range()]
}

/// The name with its prefix, as the file spells it.
pub fn tag_name<'input>(element: Xml<'_, 'input>) -> &'input str {
    xml_of(element)[1..]
        .split([' ', '\n', '\r', '\t', '/', '>'])
        .next()
        .unwrap_or_default()
}

/// The start tag after its name as the file spells it, without the attributes of these names.
pub fn attributes_but(element: Xml<'_, '_>, gone: &[&str]) -> String {
    let xml = element.document().input_text();
    let range = element.range();
    let end = match (element.first_child(), xml_of(element).strip_suffix("/>")) {
        (Some(first), _) => first.range().start - 1,
        (None, Some(open)) => range.start + open.len(),
        (None, None) => range.start + xml_of(element).rfind("></").unwrap_or(0),
    };
    let mut at = range.start + 1 + tag_name(element).len();
    let mut kept = String::new();
    for attribute in element.attributes() {
        if gone.contains(&attribute.name()) {
            kept.push_str(xml[at..attribute.range().start].trim_end());
            at = attribute.range().end;
        }
    }
    kept.push_str(xml[at..end].trim_end());
    kept
}

pub fn text_in(node: Xml<'_, '_>) -> String {
    node.descendants()
        .filter(Xml::is_text)
        .filter_map(|text| text.text())
        .collect()
}

pub fn relation_id<'a>(node: Xml<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|attribute| {
            attribute.name() == name
                && matches!(
                    attribute.namespace(),
                    Some(RELATIONSHIPS | STRICT_RELATIONSHIPS)
                )
        })
        .map(|attribute| attribute.value())
}

/// Reads pieces of a part that has these namespaces. The pieces are the children of what `read` gets.
pub fn read_piece<T>(
    xml: &str,
    namespaces: &str,
    read: impl FnOnce(Xml<'_, '_>) -> T,
) -> Result<T, String> {
    let wrapped = format!("<piece{namespaces}>{xml}</piece>");
    let parsed = roxmltree::Document::parse(&wrapped).map_err(|error| error.to_string())?;
    Ok(read(parsed.root_element()))
}

/// Adds to what an element holds, also when it holds nothing yet.
pub fn appended(element: Xml<'_, '_>, added: String) -> Edit {
    let range = element.range();
    let text = xml_of(element);
    if let Some(open) = text.strip_suffix("/>") {
        return (range, format!("{open}>{added}</{}>", tag_name(element)));
    }
    let end = range.start + text.rfind("</").unwrap_or(text.len());
    (end..end, added)
}

pub fn spliced(xml: &str, mut edits: Vec<Edit>) -> String {
    edits.sort_by_key(|(range, _)| (range.start, range.end));
    let mut new_xml = String::with_capacity(xml.len());
    let mut at = 0;
    for (range, text) in edits {
        new_xml.push_str(&xml[at..range.start]);
        new_xml.push_str(&text);
        at = range.end;
    }
    new_xml.push_str(&xml[at..]);
    new_xml
}

fn declarations(node: Xml<'_, '_>) -> impl Iterator<Item = (String, String)> {
    node.namespaces()
        .filter(|namespace| namespace.name() != Some("xml"))
        .map(|namespace| {
            let name = namespace
                .name()
                .map_or_else(|| "xmlns".to_owned(), |name| format!("xmlns:{name}"));
            let text = format!(r#" {name}="{}""#, escape(namespace.uri()));
            (name, text)
        })
}

pub fn namespaces_of(root: Xml<'_, '_>) -> String {
    declarations(root).map(|(_, text)| text).collect()
}

/// The element by itself, with the namespaces that it takes from the elements around it.
pub fn standalone(element: Xml<'_, '_>) -> String {
    let name = tag_name(element);
    let own = attributes_but(element, &[]);
    let around: String = declarations(element)
        .filter(|(name, _)| !own.contains(&format!("{name}=")))
        .map(|(_, text)| text)
        .collect();
    format!("<{name}{around}{}", &xml_of(element)[1 + name.len()..])
}

pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\t'
            | '\n'
            | '\r'
            | '\u{20}'..='\u{D7FF}'
            | '\u{E000}'..='\u{FFFD}'
            | '\u{10000}'..='\u{10FFFF}' => escaped.push(letter),
            _ => {}
        }
    }
    escaped
}
