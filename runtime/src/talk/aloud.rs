//! Writes English words the way they are said, for the voice on this device: numbers, dates, names
//! of files, short forms.

mod names;
mod numbers;

use std::{iter::Peekable, ops::Range, str::SplitWhitespace};

use crate::prose::Run;
use names::*;
use numbers::*;

const BEFORE_A_YEAR: [&str; 9] = [
    "in", "since", "of", "by", "during", "until", "from", "year", "early",
];

type Words<'a> = Peekable<SplitWhitespace<'a>>;

pub(super) fn say(pieces: &[Run]) -> String {
    let mut said = Said::default();
    for piece in pieces {
        let mut words = piece.text.split_whitespace().peekable();
        while let Some(word) = words.next() {
            said.token(word, &mut words, piece.code);
        }
    }
    if let Some(ended) = pieces
        .last()
        .and_then(|piece| piece.text.trim_end().chars().next_back())
        .filter(|sign| matches!(sign, '.' | '!' | '?'))
    {
        said.mark(ended);
    }
    said.text
}

fn list_mark(token: &str) -> Option<String> {
    let inner = token
        .trim_end_matches([',', '.', ':'])
        .strip_suffix(')')?
        .trim_start_matches('(');
    match inner.len() {
        1 if inner.chars().all(|sign| sign.is_ascii_alphabetic()) => Some(spell(inner)),
        1 | 2 if all_digits(inner) => Some(amount(inner)),
        _ => None,
    }
}

fn wraps(sign: char) -> bool {
    "()[]{}\"'`*_~<>|\u{201c}\u{201d}\u{2018}\u{2019}\u{ab}\u{bb}".contains(sign)
}

const fn ends(sign: char) -> bool {
    matches!(sign, '.' | ',' | '!' | '?' | ';' | ':' | '\u{2026}')
}

/// A token without the signs around it.
fn plain(token: &str) -> &str {
    token.trim_matches(|sign: char| wraps(sign) || ends(sign))
}

#[derive(Default)]
struct Said {
    text: String,
    last: Range<usize>,
    asides: usize,
}

impl Said {
    fn last_word(&self) -> Option<&str> {
        (!self.last.is_empty()).then(|| &self.text[self.last.clone()])
    }

    fn follows_a_mark(&self) -> bool {
        self.text.is_empty() || self.text.ends_with(ends)
    }

    fn mark(&mut self, sign: char) {
        if !self.follows_a_mark() {
            self.text.push(sign);
        }
    }

    fn push(&mut self, word: impl AsRef<str>) {
        let word = word.as_ref();
        if word.chars().all(ends) {
            if !self.follows_a_mark() {
                self.text.push_str(word);
            }
            return;
        }
        if !self.text.is_empty() {
            self.text.push(' ');
        }
        let start = self.text.len();
        self.text.push_str(word);
        self.last = start..self.text.len();
    }

    fn token(&mut self, mut token: &str, next: &mut Words<'_>, code: bool) {
        // Angle brackets around a name are decoration. Before a number they change its meaning.
        if matches!(token, "<" | ">")
            && !next.peek().is_some_and(|word| {
                word.trim_start_matches(['+', '-', '−'])
                    .starts_with(|c: char| c.is_ascii_digit())
            })
        {
            return;
        }
        if let Some(symbol) = sign(token) {
            self.push(symbol);
            return;
        }
        if token.starts_with(['<', '>', '≤', '≥'])
            && !token.trim_end_matches(ends).ends_with('>')
            && let Some(at) = token.find(|sign: char| sign.is_ascii_digit())
            && let operator = token[..at].trim_end_matches(['+', '-', '−'])
            && let Some(symbol) = sign(operator)
        {
            self.push(symbol);
            token = &token[operator.len()..];
        }
        if let Some(mark) = list_mark(token) {
            self.mark(',');
            self.push(mark);
            self.mark(',');
            return;
        }
        let opened = token.trim_start_matches(|sign: char| wraps(sign) && sign != '~');
        let aside = token.len() > opened.len() && token.starts_with(['(', '[']);
        let called = opened.trim_end_matches(wraps).trim_end_matches("()");
        let mut bare = called.trim_end_matches(|sign: char| ends(sign) || wraps(sign));
        let pointed = called.trim_end_matches(|sign: char| {
            wraps(sign) || matches!(sign, ',' | '!' | '?' | ';' | ':')
        });
        if pointed.len() > bare.len()
            && (term(&pointed.to_lowercase()).is_some() || pointed_letters(pointed).is_some())
        {
            bare = pointed;
        }
        if aside {
            self.asides += 1;
            self.mark(',');
        }
        self.core(bare, next, code);
        self.punctuate(opened[bare.len()..].trim_start_matches("()"));
    }

    fn punctuate(&mut self, rest: &str) {
        let aside_ends = self.asides > 0 && rest.contains([')', ']']);
        if aside_ends {
            self.asides -= 1;
        }
        if let Some(mark) = rest.chars().find(|sign| ends(*sign)) {
            self.mark(if mark == '…' { '.' } else { mark });
        } else if aside_ends {
            self.mark(',');
        }
    }

    /// Consume the following words only when they belong to the same date, time or quantity.
    fn core(&mut self, bare: &str, next: &mut Words<'_>, code: bool) {
        if bare.is_empty() {
            return;
        }
        self.known(bare)
            .or_else(|| self.time(bare, next))
            .or_else(|| self.number(bare, next, code))
            .unwrap_or_else(|| self.anything(bare, code));
    }

    /// Sites and terms that have a way to say them.
    fn known(&mut self, bare: &str) -> Option<()> {
        let lower = bare.to_lowercase();
        if let Some(site) = site(&lower) {
            self.push(written(site, false));
            return Some(());
        }
        if let Some(said) = term(&lower) {
            let pronoun =
                bare == "am" || bare == "AM" && !self.last_word().is_some_and(ends_a_time);
            self.push(if pronoun { bare } else { &said });
            return Some(());
        }
        None
    }

    fn time(&mut self, bare: &str, next: &mut Words<'_>) -> Option<()> {
        if let Some((day_part, time)) = bare.split_once('T')
            && let Some(date) = date(day_part)
        {
            if let Some(time) = time.get(..5).and_then(|time| clock(time, None)) {
                self.push(format!("{date}, at {time}"));
            } else {
                self.push(date);
            }
            return Some(());
        }
        if let Some(date) = date(bare) {
            self.dated(date, next);
            return Some(());
        }
        let date = next.next_if_map(|token| {
            let other = plain(token);
            month(bare)
                .zip(day(other))
                .or_else(|| month(other).zip(day(bare)))
                .ok_or(token)
        });
        if let Some((month, day)) = date {
            let date = format!("{month} {}", ordinal(day));
            if let Some(number) = next.next_if_map(|token| calendar_year(plain(token)).ok_or(token))
            {
                self.dated(format!("{date}, {}", year(number)), next);
            } else {
                self.push(date);
            }
            return Some(());
        }
        if !bare.contains(':') {
            return None;
        }
        let half = next.peek().copied().map(plain).filter(|half| {
            ["am", "pm", "a.m", "p.m"]
                .iter()
                .any(|ending| half.eq_ignore_ascii_case(ending))
        });
        self.push(clock(bare, half)?);
        if half.is_some()
            && let Some(token) = next.next()
            && let Some(mark) = token.chars().next_back()
            && ends(mark)
            && !token.to_ascii_lowercase().ends_with(".m.")
        {
            self.mark(mark);
        }
        Some(())
    }

    fn number(&mut self, bare: &str, next: &mut Words<'_>, code: bool) -> Option<()> {
        if let Some(said) = money(bare).or_else(|| percent(bare)) {
            self.push(said);
            return Some(());
        }
        if let Some(digits) = bare.strip_prefix('#').filter(|digits| all_digits(digits)) {
            if self.follows_a_mark() {
                self.push("number");
            }
            self.push(label(digits));
            return Some(());
        }
        if let Some(nth) = ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|ending| bare.strip_suffix(ending))
            .filter(|digits| all_digits(digits) && digits.len() <= LONGEST_AMOUNT)
            .and_then(|digits| digits.parse().ok())
        {
            self.push(ordinal(nth));
            return Some(());
        }
        if let Some(year) = calendar_year(bare).filter(|_| {
            self.last_word().is_some_and(|word| {
                BEFORE_A_YEAR
                    .iter()
                    .any(|before| before.eq_ignore_ascii_case(word))
            })
        }) {
            self.push(self::year(year));
            return Some(());
        }
        if let Some(read) = version(bare) {
            self.push(read);
            return Some(());
        }
        if let Some(signed) = bare
            .strip_prefix(['-', '\u{2212}'])
            .and_then(Number::read)
            .filter(|_| self.follows_a_mark() || !self.last_word().is_some_and(all_digits))
        {
            self.push(format!("minus {}", signed.said()));
            return Some(());
        }
        if let Some(more) = bare
            .strip_prefix('+')
            .filter(|more| more.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("plus");
            self.core(more, next, code);
            return Some(());
        }
        if let Some(about) = bare
            .strip_prefix('~')
            .filter(|about| about.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("about");
            self.core(about, next, code);
            return Some(());
        }
        let number = Number::read(bare);
        if let Some(number) = &number
            && let Some(&token) = next.peek()
            && let symbol = token.trim_end_matches(|sign| ends(sign) || wraps(sign))
            && let Some(unit) = number.unit(symbol, true)
        {
            next.next();
            self.push(number.said());
            self.push(unit);
            self.punctuate(&token[symbol.len()..]);
            return Some(());
        }
        let read = phonon_number(bare).or_else(|| number.map(|n| n.said()))?;
        self.push(read);
        Some(())
    }

    fn anything(&mut self, bare: &str, code: bool) {
        let place = bare.split_once('#').map_or(bare, |(place, _)| place);
        let said = measure(bare)
            .or_else(|| two_numbers(bare))
            .or_else(|| sign(bare).map(str::to_owned))
            .or_else(|| path(place))
            .or_else(|| file(place))
            .or_else(|| is_commit(bare).then(|| spell(&bare[..4])))
            .or_else(|| pointed_letters(bare));
        self.push(said.unwrap_or_else(|| written(bare, code)));
    }

    fn dated(&mut self, date: String, next: &mut Words<'_>) {
        self.push(date);
        if next.peek().is_some() {
            self.mark(',');
        }
    }
}

fn sign(text: &str) -> Option<&'static str> {
    Some(match text {
        "&" => "and",
        "+" => "plus",
        "=" | "==" => "equals",
        "!=" => "is not",
        "->" | "=>" | "\u{2192}" => "to",
        "<-" | "\u{2190}" => "from",
        ">=" | "\u{2265}" => "at least",
        "<=" | "\u{2264}" => "at most",
        ">" => "more than",
        "<" => "less than",
        "~" | "\u{2248}" => "about",
        "\u{d7}" => "times",
        "@" => "at",
        "%" => "percent",
        "#" => "number",
        "\u{2014}" | "\u{2013}" | "-" | "--" | "/" => ",",
        _ => return None,
    })
}
