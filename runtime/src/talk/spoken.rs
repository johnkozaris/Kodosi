//! What of an answer is spoken, and in which sentences: no code blocks, no tables.

use super::aloud;
use crate::prose::{self, Body, Run};

/// The first words of an answer do not wait for the whole sentence, once there are this many signs.
const FIRST_CLAUSE: usize = 40;
const FIRST_CLAUSE_MULTILINGUAL: usize = 16;
const LIST_MARK_DIGITS: usize = 3;
const SHORT_FORMS: [&str; 22] = [
    "mr.", "mrs.", "ms.", "dr.", "st.", "jr.", "sr.", "inc.", "ltd.", "co.", "ph.d.", "m.d.",
    "u.s.", "u.k.", "u.s.a.", "etc.", "vs.", "i.e.", "e.g.", "a.m.", "p.m.", "fig.",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub(super) written: String,
    pub(super) said: String,
}

#[derive(Debug, Default)]
pub(super) struct Spoken {
    fences: Fences,
    tables: Tables,
    sentences: Sentences,
    said_any: bool,
}

impl Spoken {
    pub(super) fn new(multilingual: bool) -> Self {
        Self {
            sentences: Sentences {
                multilingual,
                ..Sentences::default()
            },
            ..Self::default()
        }
    }

    pub(super) fn feed(&mut self, more: &str) -> Vec<Line> {
        let visible = self.tables.feed(&self.fences.feed(more));
        if visible.is_empty() {
            return Vec::new();
        }
        let sentences = self.sentences.feed(&visible, !self.said_any);
        self.lines(&sentences)
    }

    pub(super) fn settle(&mut self) -> Vec<Line> {
        let sentences = self.sentences.settle();
        self.lines(&sentences)
    }

    pub(super) fn end(&mut self) -> Vec<Line> {
        let tail = self.tables.feed(&self.fences.end());
        let mut sentences = self.sentences.feed(&tail, false);
        let rest = self.tables.end();
        sentences.extend(self.sentences.feed(&rest, false));
        sentences.extend(self.sentences.end());
        self.fences = Fences::default();
        self.tables = Tables::default();
        self.lines(&sentences)
    }

    fn lines(&mut self, sentences: &[Sentence]) -> Vec<Line> {
        let lines: Vec<Line> = sentences
            .iter()
            .filter_map(|sentence| line(sentence, self.sentences.multilingual))
            .collect();
        self.said_any |= !lines.is_empty();
        lines
    }
}

fn line(sentence: &Sentence, multilingual: bool) -> Option<Line> {
    let runs: Vec<Run> = if sentence.starts_line {
        let mut runs = Vec::new();
        for block in prose::blocks(&sentence.text, None, &[]) {
            if let Body::Text { runs: words } | Body::Heading { runs: words, .. } = block.body {
                if !runs.is_empty() {
                    runs.push(Run {
                        text: " ".to_owned(),
                        ..Run::default()
                    });
                }
                runs.extend(words);
            }
        }
        runs
    } else {
        prose::inline(&sentence.text, &[])
    };
    let mut written = String::new();
    let mut space = false;
    for sign in runs.iter().flat_map(|run| run.text.chars()) {
        if sign.is_whitespace() {
            space = !written.is_empty();
        } else if !sign.is_control() {
            if space {
                written.push(' ');
                space = false;
            }
            written.push(sign);
        }
    }
    let said = if multilingual {
        written.clone()
    } else {
        aloud::say(&runs)
    };
    said.chars()
        .any(char::is_alphanumeric)
        .then_some(Line { written, said })
}

#[derive(Debug, Default)]
struct Fences {
    inside: bool,
    backticks: usize,
}

impl Fences {
    fn feed(&mut self, more: &str) -> String {
        let mut visible = String::with_capacity(more.len());
        for sign in more.chars() {
            if sign == '`' {
                self.backticks += 1;
                if self.backticks == 3 {
                    self.inside = !self.inside;
                    self.backticks = 0;
                }
                continue;
            }
            self.keep_backticks(&mut visible);
            if !self.inside {
                visible.push(sign);
            }
        }
        visible
    }

    fn end(&mut self) -> String {
        let mut visible = String::new();
        self.keep_backticks(&mut visible);
        visible
    }

    fn keep_backticks(&mut self, visible: &mut String) {
        if !self.inside {
            visible.extend(std::iter::repeat_n('`', self.backticks));
        }
        self.backticks = 0;
    }
}

#[derive(Debug)]
struct Tables {
    line_start: bool,
    indent: String,
    inside: bool,
}

impl Default for Tables {
    fn default() -> Self {
        Self {
            line_start: true,
            indent: String::new(),
            inside: false,
        }
    }
}

impl Tables {
    fn feed(&mut self, more: &str) -> String {
        let mut visible = String::with_capacity(more.len());
        for sign in more.chars() {
            if sign == '\n' {
                if !self.inside {
                    visible.push_str(&self.indent);
                }
                self.indent.clear();
                visible.push('\n');
                self.line_start = true;
                self.inside = false;
                continue;
            }
            if self.line_start {
                if sign == ' ' || sign == '\t' {
                    self.indent.push(sign);
                    continue;
                }
                self.line_start = false;
                if sign == '|' {
                    self.inside = true;
                    self.indent.clear();
                    continue;
                }
                visible.push_str(&self.indent);
                self.indent.clear();
            }
            if !self.inside {
                visible.push(sign);
            }
        }
        visible
    }

    fn end(&mut self) -> String {
        let indent = std::mem::take(&mut self.indent);
        if self.inside { String::new() } else { indent }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sentence {
    text: String,
    starts_line: bool,
}

#[derive(Debug)]
struct Sentences {
    waiting: String,
    /// Byte offset of the first possible boundary that needs more text.
    scanned: usize,
    starts_line: bool,
    multilingual: bool,
}

impl Default for Sentences {
    fn default() -> Self {
        Self {
            waiting: String::new(),
            scanned: 0,
            starts_line: true,
            multilingual: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Boundary {
    Here,
    None,
    Undecided,
}

impl Sentences {
    fn feed(&mut self, text: &str, first: bool) -> Vec<Sentence> {
        // A comma at the end of the previous piece was waiting for the next character.
        let from = self
            .waiting
            .floor_char_boundary(self.scanned.saturating_sub(1));
        self.waiting.push_str(text);
        let mut sentences = self.release(false);
        if first && sentences.is_empty() {
            sentences.extend(self.first_clause(from));
        }
        sentences
    }

    fn settle(&mut self) -> Vec<Sentence> {
        self.release(true)
    }

    fn sentence(&self, text: &str) -> Sentence {
        let trimmed = text.trim_start();
        Sentence {
            text: trimmed.trim_end().to_owned(),
            starts_line: self.starts_line || text[..text.len() - trimmed.len()].contains('\n'),
        }
    }

    fn end(&mut self) -> Vec<Sentence> {
        let last = self.sentence(&self.waiting);
        self.waiting.clear();
        self.scanned = 0;
        self.starts_line = true;
        Some(last)
            .filter(|last| !last.text.is_empty())
            .into_iter()
            .collect()
    }

    fn first_clause(&mut self, from: usize) -> Option<Sentence> {
        let shortest = if self.multilingual {
            FIRST_CLAUSE_MULTILINGUAL
        } else {
            FIRST_CLAUSE
        };
        let text = &self.waiting;
        let end = text[from..]
            .match_indices([',', '，'])
            .find_map(|(offset, comma)| {
                let at = from + offset;
                let end = at + comma.len();
                let before = &text[..at];
                let after = &text[end..];
                let separates = if comma == "，" {
                    self.multilingual && !after.is_empty()
                } else {
                    after.starts_with(char::is_whitespace)
                        && !before.ends_with(|sign: char| sign.is_ascii_digit())
                };
                (separates && before.chars().take(shortest).count() == shortest).then_some(end)
            })?;
        let clause = self.sentence(&text[..end]);
        let start = text.len() - text[end..].trim_start().len();
        self.waiting.drain(..start);
        self.scanned = 0;
        self.starts_line = false;
        Some(clause)
    }

    fn release(&mut self, paused: bool) -> Vec<Sentence> {
        let text = &self.waiting;
        let mut sentences = Vec::new();
        let mut start = 0;
        let mut scanned = text.len();
        for (offset, sign) in text[self.scanned..].char_indices() {
            let at = self.scanned + offset;
            if at < start {
                continue;
            }
            let next = at + sign.len_utf8();
            if sign == '\n' && text[start..at].chars().any(char::is_alphanumeric) {
                sentences.push(self.sentence(&text[start..at]));
                self.starts_line = true;
                start = text.len() - text[next..].trim_start().len();
                continue;
            }
            let closes_here = self.multilingual
                && matches!(sign, '。' | '！' | '？' | '\u{037e}' | '؟' | '।' | '॥');
            if !closes_here && !matches!(sign, '.' | '!' | '?' | ';') {
                continue;
            }
            let rest = text[next..].trim_start_matches(closes);
            if !closes_here {
                match boundary_after(rest, self.multilingual) {
                    Boundary::Undecided if !paused => {
                        scanned = at;
                        break;
                    }
                    Boundary::None => continue,
                    Boundary::Undecided | Boundary::Here => {}
                }
            }
            if sign == '.' {
                let segment = &text[start..next];
                if ends_with_short_form(&segment.to_lowercase()) || is_list_mark(segment.trim()) {
                    continue;
                }
            }
            let end = text.len() - rest.len();
            sentences.push(self.sentence(&text[start..end]));
            start = text.len() - rest.trim_start().len();
            self.starts_line = text[end..start].contains('\n');
        }
        self.waiting.drain(..start);
        // A line of punctuation can be silent. The rest can still contain the first clause.
        self.scanned = if start == 0 { scanned } else { 0 };
        sentences
    }
}

fn boundary_after(rest: &str, multilingual: bool) -> Boundary {
    if rest.is_empty() {
        return Boundary::Undecided;
    }
    let next = rest.trim_start();
    if next.len() == rest.len() {
        return Boundary::None;
    }
    if rest[..rest.len() - next.len()].contains('\n') {
        return Boundary::Here;
    }
    let next = next.trim_start_matches(['*', '_', '`', '[', '(']);
    let Some(first) = next.chars().next() else {
        return Boundary::Undecided;
    };
    if first.is_uppercase()
        || (multilingual && first.is_alphabetic() && !first.is_lowercase())
        || matches!(first, '"' | '\'' | '\u{201c}' | '\u{2018}')
    {
        return Boundary::Here;
    }
    if !first.is_ascii_digit() {
        return Boundary::None;
    }
    let digits = next.bytes().take_while(u8::is_ascii_digit).count();
    match &next[digits..] {
        "" | "." => Boundary::Undecided,
        tail if digits <= LIST_MARK_DIGITS
            && tail
                .strip_prefix('.')
                .is_some_and(|s| s.starts_with(char::is_whitespace)) =>
        {
            Boundary::Here
        }
        _ => Boundary::None,
    }
}

fn ends_with_short_form(segment: &str) -> bool {
    SHORT_FORMS.iter().any(|short| {
        segment.strip_suffix(short).is_some_and(|before| {
            before
                .chars()
                .next_back()
                .is_none_or(|sign| !sign.is_alphanumeric())
        })
    })
}

const fn closes(sign: char) -> bool {
    matches!(
        sign,
        '*' | '_' | '`' | '"' | '\'' | ')' | ']' | '\u{201d}' | '\u{2019}'
    )
}

fn is_list_mark(segment: &str) -> bool {
    segment.strip_suffix('.').is_some_and(|digits| {
        (1..=LIST_MARK_DIGITS).contains(&digits.len())
            && digits.chars().all(|sign| sign.is_ascii_digit())
    })
}
