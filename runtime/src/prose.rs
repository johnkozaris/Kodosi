//! Markdown as every app draws it: read here once, in blocks and runs, with the links that a person
//! can follow.

mod links;
mod person;
mod reader;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use links::has_extension;
use person::Writer;
use pulldown_cmark::{Event, Options, Parser};
use reader::Reader;
use serde::Serialize;

pub use person::inline;

const MARKDOWN: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_TASKLISTS);
const DEEPEST: usize = 8;
const MOST_BLOCKS: usize = 400;
const MOST_RUNS: usize = 256;
const MOST_CHARACTERS: usize = 16 * 1024;
const MOST_TARGET: usize = 2 * 1024;
const MOST_TARGETS: usize = 64 * 1024;
const MOST_TABLE_CELLS: usize = 4 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    #[serde(flatten)]
    pub body: Body,
    pub lists: Vec<usize>,
    pub quote: usize,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Body {
    Text {
        runs: Vec<Run>,
    },
    Heading {
        level: u8,
        runs: Vec<Run>,
    },
    Code {
        language: String,
        text: String,
    },
    Table {
        sides: Vec<Side>,
        header: Vec<Vec<Run>>,
        rows: Vec<Vec<Vec<Run>>>,
    },
    Rule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "mark")]
pub enum Mark {
    Bullet,
    Number { number: u64 },
    Done,
    Todo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub text: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strong: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub emphasis: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub code: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mention: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Written {
    pub blocks: Vec<Block>,
    pub settled: usize,
    pub from: usize,
    pub drawn: usize,
}

pub fn blocks(text: &str, folder: Option<&str>, shown: &[&str]) -> Vec<Block> {
    read_blocks(&newlines(text), folder, shown, 0, usize::MAX).0
}

pub fn written(text: &str, folder: Option<&str>, shown: &[&str], drawn: usize) -> Written {
    let read = newlines(text);
    let lines = read.rfind('\n').map_or(0, |end| end + 1);
    let settle_before = if lines < read.len() {
        lines
    } else {
        usize::MAX
    };
    let (blocks, last) = read_blocks(&read, folder, shown, drawn, settle_before);
    let line = read[..last.start].rfind('\n').map_or(0, |end| end + 1);
    Written {
        blocks,
        settled: last.blocks,
        from: unread(text, line),
        drawn: last.drawn,
    }
}

struct Last {
    blocks: usize,
    start: usize,
    drawn: usize,
}

impl Last {
    fn none(drawn: usize) -> Self {
        Self {
            blocks: 0,
            start: 0,
            drawn,
        }
    }
}

fn read_blocks(
    text: &str,
    folder: Option<&str>,
    shown: &[&str],
    drawn: usize,
    settle_before: usize,
) -> (Vec<Block>, Last) {
    let shown = shown.iter().filter_map(|path| {
        let name = path.rsplit(['/', '\\']).next()?;
        has_extension(name).then_some((name, *path))
    });
    let shown = shown.collect();
    let mut reader = Reader::new(Writer::Agent { folder, shown }, MOST_TARGETS, drawn);
    let markdown = if tables_fit(text) {
        MARKDOWN
    } else {
        MARKDOWN.difference(Options::ENABLE_TABLES)
    };
    let mut depth = 0_usize;
    let mut last = Last::none(drawn);
    for (event, range) in Parser::new_ext(text, markdown).into_offset_iter() {
        let starts = depth == 0 && !matches!(event, Event::End(_));
        match event {
            Event::Start(_) => depth += 1,
            Event::End(_) => depth = depth.saturating_sub(1),
            _ => {}
        }
        if starts
            && range.start < settle_before
            && reader.rest.is_none()
            && reader.runs.is_empty()
            && !reader.blocks.is_empty()
        {
            last = Last {
                blocks: reader.blocks.len(),
                start: range.start,
                drawn: reader.drawn,
            };
        }
        reader.read(event);
    }
    let Reader {
        mut blocks,
        widths,
        rest,
        ..
    } = reader;
    for list in blocks.iter_mut().flat_map(|block| &mut block.lists) {
        *list = widths[*list];
    }
    if let Some(rest) = rest.filter(|rest| !rest.words.is_empty()) {
        blocks.push(Block {
            body: Body::Text {
                runs: vec![Run {
                    text: rest.words,
                    ..Run::default()
                }],
            },
            lists: Vec::new(),
            quote: 0,
            mark: None,
        });
    }
    (blocks, last)
}

fn unread(text: &str, read: usize) -> usize {
    if !text.contains('\r') {
        return read;
    }
    let bytes = text.as_bytes();
    let mut at = 0;
    for _ in 0..read {
        at += if bytes[at..].starts_with(b"\r\n") {
            2
        } else {
            1
        };
    }
    at
}

fn newlines(text: &str) -> Cow<'_, str> {
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

fn tables_fit(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let mut cells = 0;
    for (at, line) in lines.iter().enumerate() {
        let Some(columns) = head_columns(line) else {
            continue;
        };
        let rows = lines[at + 1..]
            .iter()
            .take((MOST_TABLE_CELLS - cells) / columns + 1)
            .take_while(|line| !line.chars().all(|sign| sign == ' ' || sign == '\t'))
            .count();
        cells += columns * (rows + 1);
        if cells > MOST_TABLE_CELLS {
            return false;
        }
    }
    true
}

fn head_columns(line: &str) -> Option<usize> {
    let line = line
        .trim_start_matches(['>', ' ', '\t'])
        .trim_end_matches([' ', '\t']);
    let marks = line.contains('|')
        && line.contains('-')
        && line.chars().all(|sign| "|-: \t".contains(sign));
    let inner = line.strip_prefix('|').unwrap_or(line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    marks.then(|| inner.split('|').count())
}
