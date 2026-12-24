//! Writes English words the way they are said, for the voice on this device: numbers, dates, names
//! of files, short forms.

mod names;
mod numbers;

use names::*;
use numbers::*;

const APART_UNITS: [&str; 19] = [
    "ms", "s", "sec", "secs", "min", "mins", "h", "hr", "hrs", "KB", "kB", "MB", "GB", "TB", "Hz",
    "kHz", "MHz", "GHz", "px",
];

const BEFORE_A_YEAR: [&str; 9] = [
    "in", "since", "of", "by", "during", "until", "from", "year", "early",
];

#[derive(Debug, Clone, Copy)]
pub(super) struct Piece<'a> {
    pub(super) text: &'a str,
    pub(super) code: bool,
}

pub(super) fn say(pieces: &[Piece<'_>]) -> String {
    let mut said = Said::default();
    for piece in pieces {
        let tokens: Vec<&str> = piece.text.split_whitespace().collect();
        let mut at = 0;
        while at < tokens.len() {
            at += said.token(&tokens[at..], piece.code);
        }
    }
    let ended = pieces
        .last()
        .and_then(|piece| piece.text.trim_end().chars().next_back())
        .filter(|sign| matches!(sign, '.' | '!' | '?'));
    let mut said = said.finish();
    if let Some(ended) = ended
        && !said.is_empty()
        && !said.ends_with(ends)
    {
        said.push(ended);
    }
    said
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
fn plain<'a>(token: &&'a str) -> &'a str {
    token.trim_matches(|sign: char| wraps(sign) || ends(sign))
}

#[derive(Default)]
struct Said {
    words: Vec<String>,
    asides: usize,
}

impl Said {
    fn finish(self) -> String {
        let mut text = String::new();
        for word in self.words {
            let mark_only = word.chars().all(ends);
            if mark_only {
                if text.ends_with(ends) || text.is_empty() {
                    continue;
                }
            } else if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word);
        }
        text
    }

    fn last_word(&self) -> Option<&str> {
        self.words
            .iter()
            .rev()
            .find(|word| !word.chars().all(ends))
            .map(String::as_str)
    }

    fn follows_a_mark(&self) -> bool {
        self.words.last().is_none_or(|word| word.ends_with(ends))
    }

    fn push(&mut self, said: impl Into<String>) {
        let said = said.into();
        if !said.is_empty() {
            self.words.push(said);
        }
    }

    fn token(&mut self, tokens: &[&str], code: bool) -> usize {
        let Some(token) = tokens.first() else {
            return 0;
        };
        if let Some(mark) = list_mark(token) {
            if !self.follows_a_mark() {
                self.push(",");
            }
            self.push(mark);
            self.push(",");
            return 1;
        }
        let opened = token.trim_start_matches(|sign: char| wraps(sign) && sign != '~');
        let aside = token.len() > opened.len() && token.starts_with(['(', '[']);
        let called = opened.trim_end_matches(wraps).trim_end_matches("()");
        let mut bare = called.trim_end_matches(|sign: char| ends(sign) || wraps(sign));
        let pointed = called.trim_end_matches(|sign: char| {
            wraps(sign) || matches!(sign, ',' | '!' | '?' | ';' | ':')
        });
        if pointed.len() > bare.len()
            && (term(pointed).is_some() || pointed_letters(pointed).is_some())
        {
            bare = pointed;
        }
        let mark = called[bare.len()..]
            .chars()
            .find(|sign| ends(*sign))
            .or_else(|| opened[called.len()..].chars().find(|sign| ends(*sign)))
            .map(|sign| if sign == '\u{2026}' { '.' } else { sign });
        if aside {
            self.asides += 1;
            if !self.follows_a_mark() {
                self.push(",");
            }
        }
        let rest = opened[bare.len()..].trim_start_matches("()");
        let aside_ends = self.asides > 0 && rest.contains([')', ']']);
        let said = self.core(bare, tokens.get(1..).unwrap_or_default(), code);
        if aside_ends {
            self.asides -= 1;
        }
        if let Some(mark) = mark {
            self.push(mark.to_string());
        } else if aside_ends {
            self.push(",");
        }
        said
    }

    /// Says one word, or a few that belong together. Answers with how many tokens it said.
    fn core(&mut self, bare: &str, next: &[&str], code: bool) -> usize {
        if bare.is_empty() {
            return 1;
        }
        self.known(bare)
            .or_else(|| self.time(bare, next))
            .or_else(|| self.number(bare, next, code))
            .unwrap_or_else(|| {
                self.anything(bare, code);
                1
            })
    }

    /// Sites and terms that have a way to say them.
    fn known(&mut self, bare: &str) -> Option<usize> {
        let lower = bare.to_lowercase();
        if let Some(site) = site(&lower) {
            self.push(written(site, false));
            return Some(1);
        }
        if let Some(said) = term(bare) {
            let pronoun =
                bare == "am" || bare == "AM" && !self.last_word().is_some_and(ends_a_time);
            self.push(if pronoun { bare.to_owned() } else { said });
            return Some(1);
        }
        None
    }

    fn time(&mut self, bare: &str, next: &[&str]) -> Option<usize> {
        let peek = |at: usize| next.get(at).map(plain);
        if let Some((day_part, time)) = bare.split_once('T')
            && let Some(date) = date(day_part)
        {
            let time = time.get(..5).and_then(|time| clock(time, None));
            self.push(time.map_or_else(|| date.clone(), |time| format!("{date}, at {time}")));
            return Some(1);
        }
        if let Some(date) = date(bare) {
            self.dated(date, next.first().copied());
            return Some(1);
        }
        if let Some(month) = month(bare)
            && let Some(day) = peek(0).and_then(day)
        {
            return Some(2 + self.month_day(month, day, peek(1), next.get(2).copied()));
        }
        if let Some(day) = day(bare)
            && let Some(month) = peek(0).and_then(month)
        {
            return Some(2 + self.month_day(month, day, peek(1), next.get(2).copied()));
        }
        let half = peek(0)
            .filter(|half| matches!(&*half.to_ascii_lowercase(), "am" | "pm" | "a.m" | "p.m"));
        if let Some(time) = clock(bare, half) {
            self.push(time);
            let mark = half.and_then(|_| next.first()).and_then(|token| {
                token
                    .chars()
                    .next_back()
                    .filter(|sign| ends(*sign) && !token.to_ascii_lowercase().ends_with(".m."))
            });
            if let Some(mark) = mark {
                self.push(mark.to_string());
            }
            return Some(1 + usize::from(half.is_some()));
        }
        None
    }

    fn number(&mut self, bare: &str, next: &[&str], code: bool) -> Option<usize> {
        if let Some(said) = money(bare).or_else(|| percent(bare)) {
            self.push(said);
            return Some(1);
        }
        if let Some(digits) = bare.strip_prefix('#').filter(|digits| all_digits(digits)) {
            if self.follows_a_mark() {
                self.push("number");
            }
            self.push(label(digits));
            return Some(1);
        }
        if let Some(nth) = ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|ending| bare.strip_suffix(ending))
            .filter(|digits| all_digits(digits) && digits.len() <= LONGEST_AMOUNT)
            .and_then(|digits| digits.parse().ok())
        {
            self.push(ordinal(nth));
            return Some(1);
        }
        if let Some(year) = calendar_year(bare).filter(|_| {
            self.last_word()
                .is_some_and(|word| BEFORE_A_YEAR.contains(&&*word.to_lowercase()))
        }) {
            self.push(self::year(year));
            return Some(1);
        }
        if let Some(version) = version(bare) {
            self.push(version);
            return Some(1);
        }
        if let Some(signed) = bare
            .strip_prefix(['-', '\u{2212}'])
            .and_then(Number::read)
            .filter(|_| self.follows_a_mark() || !self.last_word().is_some_and(all_digits))
        {
            self.push(format!("minus {}", signed.said()));
            return Some(1);
        }
        if let Some(more) = bare
            .strip_prefix('+')
            .filter(|more| more.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("plus");
            return Some(self.core(more, next, code));
        }
        if let Some(about) = bare
            .strip_prefix('~')
            .filter(|about| about.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("about");
            return Some(self.core(about, next, code));
        }
        if let Some(number) = Number::read(bare) {
            let unit = next.first().map(plain).and_then(|unit| {
                APART_UNITS
                    .contains(&unit)
                    .then(|| JOINED_UNITS.iter().find(|(known, _, _)| *known == unit))
                    .flatten()
            });
            self.push(number.said());
            if let Some((_, one, many)) = unit {
                self.push(if number.is_one() { *one } else { *many });
                let mark = next
                    .first()
                    .and_then(|token| token.chars().rev().find(|sign| ends(*sign)));
                if let Some(mark) = mark {
                    self.push(mark.to_string());
                }
                return Some(2);
            }
            return Some(1);
        }
        None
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

    fn dated(&mut self, date: String, next: Option<&str>) {
        self.push(date);
        if next.is_some() {
            self.push(",");
        }
    }

    fn month_day(
        &mut self,
        month: &str,
        day: u64,
        year_token: Option<&str>,
        after: Option<&str>,
    ) -> usize {
        let said = format!("{month} {}", ordinal(day));
        if let Some(year) = year_token.and_then(calendar_year) {
            self.dated(format!("{said}, {}", self::year(year)), after);
            1
        } else {
            self.push(said);
            0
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
