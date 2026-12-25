//! A page or a diff from a file, as the canvas shows it without the network.

use base64::Engine as _;
use pulldown_cmark::{Options, Parser, html};

use crate::{pipe::BASE64, text::escape_html};

const MARKDOWN: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_GFM)
    .union(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS)
    .union(Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS);

pub(super) fn page(name: &str, source: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(source);
    let extension = std::path::Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase);
    let body = match extension.as_deref() {
        Some("md" | "markdown") => {
            let mut body = String::with_capacity(text.len() * 2);
            html::push_html(&mut body, Parser::new_ext(&text, MARKDOWN));
            body
        }
        Some("diff" | "patch") => diff(&text),
        Some("svg") => return drawing(name, source),
        _ => format!("<pre><code>{}</code></pre>", escape_html(&text)),
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title>{}</head><body><main>{body}</main></body></html>",
        escape_html(name),
        style()
    )
    .into_bytes()
}

/// A drawing that fills its page. As a picture it runs no script and loads nothing.
fn drawing(name: &str, source: &[u8]) -> Vec<u8> {
    // The paper of the notes, where such a sketch belongs.
    let paper = if name.to_ascii_lowercase().ends_with(".ink.svg") {
        "#faf8f3"
    } else {
        "#fff"
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>html,body{{height:100%;margin:0;background:{paper}}}img{{display:block;width:100%;height:100%;object-fit:contain}}</style></head><body><img alt=\"\" src=\"data:image/svg+xml;base64,{}\"></body></html>",
        escape_html(name),
        BASE64.encode(source)
    )
    .into_bytes()
}

fn diff(text: &str) -> String {
    let mut body = String::with_capacity(text.len() * 2);
    body.push_str("<pre><code>");
    for line in text.lines() {
        let class = if line.starts_with("diff --git ") {
            Some("eyebrow")
        } else if ["--- ", "+++ ", "index ", "new file", "deleted file", "@@"]
            .iter()
            .any(|start| line.starts_with(start))
        {
            Some("note")
        } else if line.starts_with('+') {
            Some("good")
        } else if line.starts_with('-') {
            Some("bad")
        } else {
            None
        };
        let line = escape_html(line);
        body += &class.map_or_else(
            || format!("{line}\n"),
            |class| format!("<span class=\"{class}\">{line}</span>\n"),
        );
    }
    body.push_str("</code></pre>");
    body
}

fn style() -> &'static str {
    let template = crate::skills::PAGE;
    template
        .find("<style>")
        .zip(template.find("</style>"))
        .map_or("", |(start, end)| &template[start..end + "</style>".len()])
}

pub(super) fn network_reference(source: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(source);
    let lower = text.to_ascii_lowercase();
    let attribute = [
        "src=\"http",
        "src='http",
        "src=http",
        "url(http",
        "url(\"http",
        "url('http",
        "@import \"http",
        "@import 'http",
    ]
    .iter()
    .filter_map(|needle| lower.find(needle))
    .min();
    let mut link = None;
    let mut from = 0;
    while let Some(start) = lower[from..].find("<link").map(|at| from + at) {
        let end = lower[start..]
            .find('>')
            .map_or(lower.len(), |at| start + at);
        let tag = &lower[start..end];
        link = tag
            .find("href=\"http")
            .or_else(|| tag.find("href='http"))
            .map(|at| start + at);
        if link.is_some() {
            break;
        }
        from = end;
    }
    let at = attribute.into_iter().chain(link).min()?;
    let start = at + lower[at..].find("http")?;
    Some(
        text[start..]
            .chars()
            .take_while(|character| !matches!(character, '"' | '\'' | ')' | ' ' | '>'))
            .take(120)
            .collect(),
    )
}
