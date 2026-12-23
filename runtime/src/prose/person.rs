//! What a person wrote: Markdown in one line at a time, with the names that it mentions kept whole.

use std::{borrow::Cow, collections::HashSet, ops::RangeInclusive};

use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

use super::{Body, MOST_TARGETS, Run, links::addresses, newlines, reader::Reader};

pub(super) const PERSON_TARGETS: usize = 4;

pub(super) const LINE_STARTS: [char; 16] = [
    '\u{a0}', '\u{1680}', '\u{2000}', '\u{2001}', '\u{2002}', '\u{2003}', '\u{2004}', '\u{2005}',
    '\u{2006}', '\u{2007}', '\u{2008}', '\u{2009}', '\u{200a}', '\u{202f}', '\u{205f}', '\u{3000}',
];

const STAND_INS: [RangeInclusive<char>; 2] =
    ['\u{f0000}'..='\u{ffffd}', '\u{100000}'..='\u{10fffd}'];

const MARKS: [char; 12] = ['\\', '`', '*', '_', '~', '[', ']', '!', '<', '&', '|', '\0'];

pub fn inline(text: &str, names: &[Vec<String>]) -> Vec<Run> {
    let text = newlines(text);
    let taken: HashSet<char> = text
        .chars()
        .filter(|sign| is_stand_in(*sign) || LINE_STARTS.contains(sign))
        .collect();
    let mut stand_ins = STAND_INS
        .into_iter()
        .flatten()
        .filter(|sign| !taken.contains(sign));
    let ampersand = stand_ins.next();
    let line_start = LINE_STARTS.into_iter().find(|sign| !taken.contains(sign));
    let keep = |said: &mut String, words: &str| match ampersand {
        Some(ampersand) => said.extend(
            words
                .chars()
                .map(|sign| if sign == '&' { ampersand } else { sign }),
        ),
        None => said.push_str(words),
    };
    let mut addresses = addresses(&text).into_iter().peekable();
    let mut said = String::with_capacity(text.len());
    let mut mentions = Vec::new();
    let mut from = 0;
    let aliases = names
        .iter()
        .enumerate()
        .flat_map(|(target, names)| names.iter().map(move |name| (target, name.as_str())));
    for (range, name) in crate::names::mentions(&text, aliases) {
        while addresses
            .next_if(|address| address.end <= range.start)
            .is_some()
        {}
        let in_address = addresses
            .peek()
            .is_some_and(|address| address.contains(&range.start));
        let written = &text[range.clone()];
        if in_address || range.start < from || written.contains('\n') {
            continue;
        }
        let Some(stand_in) = stand_ins.next() else {
            break;
        };
        keep(&mut said, &text[from..range.start]);
        said.push(stand_in);
        mentions.push(Mention {
            stand_in,
            name,
            written: written.to_owned(),
        });
        from = range.end;
    }
    keep(&mut said, &text[from..]);
    let writer = Writer::Person {
        line_start,
        ampersand,
        mentions,
    };
    let room = MOST_TARGETS.max(PERSON_TARGETS * text.len());
    let mut reader = Reader::new(writer, room, 0);
    let mut markdown = String::new();
    for (at, line) in said.split('\n').enumerate() {
        if at > 0 {
            reader.say("\n", false);
        }
        let words = line.trim_end_matches([' ', '\t']);
        match (line_start, ampersand) {
            (Some(line_start), Some(_)) if words.len() <= 2048 && words.contains(MARKS) => {
                markdown.clear();
                markdown.push(line_start);
                markdown.push_str(words);
                for event in Parser::new_ext(&markdown, Options::ENABLE_STRIKETHROUGH) {
                    if !matches!(
                        event,
                        Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph)
                    ) {
                        reader.read(event);
                    }
                }
            }
            _ => reader.say(words, false),
        }
        reader.say(&line[words.len()..], false);
    }
    reader.flush();
    reader
        .blocks
        .into_iter()
        .flat_map(|block| match block.body {
            Body::Text { runs } => runs,
            _ => Vec::new(),
        })
        .collect()
}

fn is_stand_in(sign: char) -> bool {
    STAND_INS.iter().any(|plane| plane.contains(&sign))
}

pub(super) enum Writer<'a> {
    Agent {
        folder: Option<&'a str>,
        shown: Vec<(&'a str, &'a str)>,
    },
    Person {
        line_start: Option<char>,
        ampersand: Option<char>,
        mentions: Vec<Mention>,
    },
}

impl Default for Writer<'_> {
    fn default() -> Self {
        Self::Agent {
            folder: None,
            shown: Vec::new(),
        }
    }
}

pub(super) struct Mention {
    stand_in: char,
    name: usize,
    written: String,
}

impl Writer<'_> {
    pub(super) fn unmarked<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let Self::Person {
            line_start,
            ampersand,
            ..
        } = self
        else {
            return Cow::Borrowed(text);
        };
        if !text.contains(|sign| Some(sign) == *line_start || Some(sign) == *ampersand) {
            return Cow::Borrowed(text);
        }
        Cow::Owned(
            text.chars()
                .filter(|sign| Some(*sign) != *line_start)
                .map(|sign| if Some(sign) == *ampersand { '&' } else { sign })
                .collect(),
        )
    }

    fn mention(&self, sign: char) -> Option<&Mention> {
        let Self::Person { mentions, .. } = self else {
            return None;
        };
        if !is_stand_in(sign) {
            return None;
        }
        let at = mentions
            .binary_search_by_key(&sign, |mention| mention.stand_in)
            .ok()?;
        mentions.get(at)
    }

    fn holds_mentions(&self, text: &str) -> bool {
        matches!(self, Self::Person { mentions, .. } if !mentions.is_empty())
            && text.chars().any(|sign| self.mention(sign).is_some())
    }

    pub(super) fn written<'t>(&self, text: &'t str) -> Cow<'t, str> {
        let text = self.unmarked(text);
        if !self.holds_mentions(&text) {
            return text;
        }
        let mut written = String::with_capacity(text.len());
        for sign in text.chars() {
            match self.mention(sign) {
                Some(mention) => written.push_str(&mention.written),
                None => written.push(sign),
            }
        }
        Cow::Owned(written)
    }

    pub(super) fn mentioned(&self, mut run: Run) -> Vec<Run> {
        if !self.holds_mentions(&run.text) {
            return vec![run];
        }
        if run.link.is_some() || run.file.is_some() {
            run.text = self.written(&run.text).into_owned();
            return vec![run];
        }
        let text = std::mem::take(&mut run.text);
        let mut runs = Vec::new();
        let mut words = String::new();
        for sign in text.chars() {
            let Some(mention) = self.mention(sign) else {
                words.push(sign);
                continue;
            };
            if !words.is_empty() {
                runs.push(Run {
                    text: std::mem::take(&mut words),
                    ..run.clone()
                });
            }
            runs.push(Run {
                text: mention.written.clone(),
                mention: Some(mention.name),
                ..run.clone()
            });
        }
        if !words.is_empty() {
            runs.push(Run { text: words, ..run });
        }
        runs
    }
}
