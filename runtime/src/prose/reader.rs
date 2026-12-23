//! Reads Markdown into the blocks that an app draws.

use percent_encoding::percent_decode_str;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, LinkType, Tag, TagEnd};

use super::{
    Block, Body, DEEPEST, MOST_BLOCKS, MOST_CHARACTERS, MOST_RUNS, Mark, Run, Side,
    links::{Target, file, found, is_scheme, starts_as, without_line},
    person::Writer,
};

#[derive(Default)]
pub(super) struct Reader<'a> {
    writer: Writer<'a>,
    pub(super) blocks: Vec<Block>,
    quote: usize,
    lists: Vec<List>,
    pub(super) widths: Vec<usize>,
    mark: Option<Mark>,
    pub(super) runs: Vec<Run>,
    strong: usize,
    emphasis: usize,
    struck: usize,
    targets: Vec<Target>,
    code: Option<(String, String)>,
    table: Option<Table>,
    pub(super) drawn: usize,
    room: usize,
    pub(super) rest: Option<Rest>,
}

impl<'a> Reader<'a> {
    pub(super) fn new(writer: Writer<'a>, room: usize, drawn: usize) -> Self {
        Self {
            writer,
            room,
            drawn,
            ..Self::default()
        }
    }

    pub(super) fn read(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&text);
                } else {
                    self.say(&text, false);
                }
            }
            Event::Code(text) => self.say(&text, true),
            Event::SoftBreak | Event::HardBreak => self.say("\n", false),
            Event::Html(text) => self.say(&text, false),
            Event::InlineHtml(text) => {
                let tag: String = text.chars().filter(|sign| !sign.is_whitespace()).collect();
                let line = matches!(self.writer, Writer::Agent { .. })
                    && ["<br>", "<br/>"].contains(&tag.to_ascii_lowercase().as_str());
                self.say(if line { "\n" } else { &text }, false);
            }
            Event::Rule => {
                self.flush();
                self.put(Body::Rule);
            }
            Event::TaskListMarker(done) => {
                self.mark = Some(if done { Mark::Done } else { Mark::Todo });
            }
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Emphasis => self.emphasis += 1,
            Tag::Strong => self.strong += 1,
            Tag::Strikethrough => self.struck += 1,
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let target = if link_type == LinkType::Email {
                    Target::Web(format!("mailto:{dest_url}"))
                } else {
                    self.target(&dest_url)
                };
                self.targets.push(target.followed());
            }
            Tag::Image { dest_url, .. } => {
                let target = self.target(&dest_url);
                self.targets.push(target.followed());
            }
            Tag::TableCell => {}
            block => {
                self.flush();
                match block {
                    Tag::BlockQuote(_) => self.quote += 1,
                    Tag::CodeBlock(kind) => {
                        let language = match kind {
                            CodeBlockKind::Fenced(info) => info
                                .split([' ', ',', '{'])
                                .next()
                                .unwrap_or_default()
                                .to_lowercase(),
                            CodeBlockKind::Indented => String::new(),
                        };
                        self.code = Some((language, String::new()));
                    }
                    Tag::List(first) => {
                        if self.mark.is_some() {
                            self.put(Body::Text { runs: Vec::new() });
                        }
                        self.lists.push(List {
                            next: first,
                            width: self.widths.len(),
                        });
                        self.widths.push(0);
                    }
                    Tag::Item => {
                        self.mark = self
                            .lists
                            .last_mut()
                            .map(|list| list.sign(&mut self.widths));
                    }
                    Tag::Table(sides) => {
                        self.table = Some(Table {
                            sides: sides
                                .into_iter()
                                .map(|side| match side {
                                    Alignment::None | Alignment::Left => Side::Start,
                                    Alignment::Center => Side::Center,
                                    Alignment::Right => Side::End,
                                })
                                .collect(),
                            ..Table::default()
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Emphasis => self.emphasis = self.emphasis.saturating_sub(1),
            TagEnd::Strong => self.strong = self.strong.saturating_sub(1),
            TagEnd::Strikethrough => self.struck = self.struck.saturating_sub(1),
            TagEnd::Link | TagEnd::Image => {
                self.targets.pop();
            }
            TagEnd::Heading(level) => {
                let runs = self.said();
                self.put(Body::Heading {
                    level: level as u8,
                    runs,
                });
            }
            TagEnd::HtmlBlock => {
                if let Some(last) = self.runs.last_mut() {
                    last.text.truncate(last.text.trim_end_matches('\n').len());
                }
                self.flush();
            }
            TagEnd::CodeBlock => {
                if let Some((language, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    self.put(Body::Code { language, text });
                }
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::Item => {
                self.flush();
                if self.mark.is_some() {
                    self.put(Body::Text { runs: Vec::new() });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let cell = self.said();
                if let Some(table) = &mut self.table {
                    table.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = &mut self.table {
                    table.header = std::mem::take(&mut table.row);
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    self.put(Body::Table {
                        sides: table.sides,
                        header: table.header,
                        rows: table.rows,
                    });
                }
            }
            _ => self.flush(),
        }
    }

    pub(super) fn say(&mut self, text: &str, code: bool) {
        let text = self.writer.unmarked(text);
        if text.is_empty() {
            return;
        }
        let looks = (self.strong > 0, self.emphasis > 0, code, self.struck > 0);
        let (link, file) = match self.targets.last() {
            Some(Target::Web(address)) => (Some(address.as_str()), None),
            Some(Target::File(path)) => (None, Some(path.as_str())),
            Some(Target::Words) | None => (None, None),
        };
        if let Some(last) = self.runs.last_mut()
            && (last.strong, last.emphasis, last.code, last.struck) == looks
            && last.link.as_deref() == link
            && last.file.as_deref() == file
        {
            last.text.push_str(&text);
            return;
        }
        let bytes = link.or(file).map_or(0, str::len);
        let leads = bytes <= self.room;
        if leads {
            self.room -= bytes;
        }
        let (strong, emphasis, code, struck) = looks;
        self.runs.push(Run {
            text: text.into_owned(),
            strong,
            emphasis,
            code,
            struck,
            link: link.filter(|_| leads).map(str::to_owned),
            file: file.filter(|_| leads).map(str::to_owned),
            mention: None,
        });
    }

    fn said(&mut self) -> Vec<Run> {
        let writer = &self.writer;
        let room = &mut self.room;
        let runs = std::mem::take(&mut self.runs)
            .into_iter()
            .flat_map(|run| found(run, writer, room))
            .flat_map(|run| writer.mentioned(run))
            .collect();
        match writer {
            Writer::Agent { .. } => held(runs),
            Writer::Person { .. } => runs,
        }
    }

    pub(super) fn flush(&mut self) {
        if !self.runs.is_empty() {
            let runs = self.said();
            self.put(Body::Text { runs });
        }
    }

    fn put(&mut self, body: Body) {
        let mark = self.mark.take();
        let drawn = match &body {
            Body::Table { header, rows, .. } => {
                header.len() + rows.iter().map(Vec::len).sum::<usize>()
            }
            _ => 1,
        }
        .max(1);
        if self.rest.is_some() || self.drawn + drawn >= MOST_BLOCKS {
            self.rest.get_or_insert_with(Rest::default).add(&body);
            return;
        }
        self.drawn += drawn;
        let lists = self
            .lists
            .split_last()
            .map_or_else(Vec::new, |(innermost, outer)| {
                outer
                    .iter()
                    .take(DEEPEST - 1)
                    .chain([innermost])
                    .map(|list| list.width)
                    .collect()
            });
        self.blocks.push(Block {
            body,
            lists,
            quote: self.quote.min(DEEPEST),
            mark,
        });
    }

    fn target(&self, address: &str) -> Target {
        let address = self.writer.written(address);
        if ["http://", "https://", "mailto:"]
            .iter()
            .any(|start| starts_as(&address, start))
        {
            return Target::Web(address.into_owned());
        }
        let Writer::Agent { folder, .. } = self.writer else {
            return Target::Words;
        };
        let local = "file://";
        let path = if starts_as(&address, local) {
            &address[local.len()..]
        } else {
            &address
        };
        let path = without_line(path.split_once('#').map_or(path, |(path, _)| path));
        let named = path
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.len() > 1 && scheme.chars().all(is_scheme));
        if named {
            return Target::Words;
        }
        let path = percent_decode_str(path).decode_utf8_lossy();
        file(&path, folder, true).map_or(Target::Words, Target::File)
    }
}

#[derive(Default)]
pub(super) struct Rest {
    pub(super) words: String,
    characters: usize,
    full: bool,
}

impl Rest {
    fn add(&mut self, body: &Body) {
        if self.full {
            return;
        }
        let words = body.words();
        if words.trim().is_empty() {
            return;
        }
        let mut words = if self.words.is_empty() {
            words
        } else {
            format!("\n{words}")
        };
        self.full = cut(&mut words, MOST_CHARACTERS.saturating_sub(self.characters));
        self.characters += words.chars().count();
        self.words.push_str(&words);
    }
}

struct List {
    next: Option<u64>,
    width: usize,
}

impl List {
    fn sign(&mut self, widths: &mut [usize]) -> Mark {
        let Some(number) = self.next else {
            return Mark::Bullet;
        };
        self.next = Some(number.saturating_add(1));
        let longest = &mut widths[self.width];
        *longest = (*longest).max(number.to_string().len());
        Mark::Number { number }
    }
}

#[derive(Default)]
pub(super) struct Table {
    sides: Vec<Side>,
    header: Vec<Vec<Run>>,
    rows: Vec<Vec<Vec<Run>>>,
    row: Vec<Vec<Run>>,
}

impl Body {
    pub(super) fn words(&self) -> String {
        let line = |runs: &[Run]| runs.iter().map(|run| run.text.as_str()).collect::<String>();
        match self {
            Self::Text { runs } | Self::Heading { runs, .. } => line(runs),
            Self::Code { text, .. } => text.clone(),
            Self::Table { header, rows, .. } => std::iter::once(header)
                .chain(rows)
                .map(|row| {
                    row.iter()
                        .map(|cell| line(cell))
                        .collect::<Vec<_>>()
                        .join(" | ")
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Self::Rule => String::new(),
        }
    }
}

fn held(mut runs: Vec<Run>) -> Vec<Run> {
    if runs.len() > MOST_RUNS {
        let text = runs.drain(MOST_RUNS - 1..).map(|run| run.text).collect();
        runs.push(Run {
            text,
            ..Run::default()
        });
    }
    let mut left = MOST_CHARACTERS;
    let mut kept = runs.len();
    for (at, run) in runs.iter_mut().enumerate() {
        if cut(&mut run.text, left) {
            kept = at + 1;
            break;
        }
        left -= run.text.chars().count();
    }
    runs.truncate(kept);
    runs
}

fn cut(words: &mut String, most: usize) -> bool {
    let Some((end, _)) = words.char_indices().nth(most) else {
        return false;
    };
    words.truncate(end);
    words.push('…');
    true
}
