//! Names of files, code and short forms as words.

use super::numbers::*;
use crate::paths::begins_a_path;

const WORD_ENDINGS: &str = "toml yaml lock env swift gradle log zip proto go";
const OTHER_ENDINGS: [(&str, &str); 4] = [
    ("json", "jason"),
    ("yml", "yaml"),
    ("txt", "text"),
    ("plist", "P list"),
];
const SPELLED_ENDINGS: &str = "rs md ts tsx js jsx mjs py kt kts c h cpp hpp cs rb sh zsh html css \
    xml sql png jpg svg pdf docx xlsx pptx csv wav mp3 mp4 onnx gguf gz tar qml";

/// Short forms that are read letter by letter.
const LETTERS: &str = "ai am api aws cd ci cli cpu css db dns ffi gpu html http https id ide ios ip \
    js jwt llm mcp ml npm os pdf pm pr pty qa sdk ssh ssl stt tcp tls ts tts udp ui url usb utc utf \
    ux vm vpn wip";

/// Short forms with words of their own.
const TERMS: [(&str, &str); 32] = [
    ("ctrl", "control"),
    ("cmd", "command"),
    ("esc", "escape"),
    ("apis", "A P I's"),
    ("ids", "I D's"),
    ("llms", "L L M's"),
    ("prs", "P R's"),
    ("urls", "U R L's"),
    ("vms", "V M's"),
    ("e2e", "end to end"),
    ("ipados", "I pad O S"),
    ("json", "jason"),
    ("macos", "mac O S"),
    ("oauth", "O auth"),
    ("ok", "okay"),
    ("sql", "sequel"),
    ("wifi", "wifi"),
    ("e.g.", "for example"),
    ("e.g", "for example"),
    ("i.e.", "that is"),
    ("i.e", "that is"),
    ("etc.", "et cetera"),
    ("etc", "et cetera"),
    ("vs.", "versus"),
    ("vs", "versus"),
    ("w/", "with"),
    ("w/o", "without"),
    ("a.m.", "A M"),
    ("p.m.", "P M"),
    ("approx.", "approximately"),
    ("no.", "number"),
    ("24/7", "twenty-four seven"),
];

const STRESSED: [&str; 44] = [
    "A", "ADD", "ALL", "AN", "AND", "ANY", "AS", "AT", "BUG", "BY", "DO", "DONE", "END", "FAIL",
    "FIX", "FOR", "GET", "GO", "HEAD", "I", "IF", "IN", "IS", "IT", "MAIN", "MUST", "NEW", "NO",
    "NONE", "NOT", "NOTE", "NULL", "OF", "OFF", "ON", "ONLY", "OR", "OUT", "PASS", "RUN", "STOP",
    "THE", "TODO", "TRUE",
];

const VOWELLESS: [&str; 16] = [
    "hmm", "mm", "mhm", "shh", "psst", "nth", "brr", "tsk", "pfft", "grr", "mr", "mrs", "ms", "dr",
    "jr", "sr",
];

fn has(words: &str, wanted: &str) -> bool {
    words.split(' ').any(|word| word == wanted)
}

pub(super) fn spell(letters: &str) -> String {
    let mut said = String::with_capacity(2 * letters.len());
    for letter in letters.chars() {
        if !said.is_empty() {
            said.push(' ');
        }
        if let Some(value) = letter.to_digit(10) {
            said.push_str(digit(value));
        } else {
            said.push(letter.to_ascii_uppercase());
        }
    }
    said
}

/// How a short form is said, if the text is one.
pub(super) fn term(lower: &str) -> Option<String> {
    if has(LETTERS, lower) {
        return Some(spell(lower));
    }
    let known = TERMS.iter().find(|(term, _)| *term == lower);
    known.map(|(_, said)| (*said).to_owned())
}

fn is_many(word: &str) -> Option<&str> {
    word.strip_suffix('s')
        .filter(|one| one.len() >= 2 && one.chars().all(|sign| sign.is_ascii_uppercase()))
}

pub(super) fn is_commit(text: &str) -> bool {
    (7..=40).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && text.bytes().any(|byte| byte.is_ascii_digit())
        && text.bytes().any(|byte| byte.is_ascii_alphabetic())
}

pub(super) fn site(lower: &str) -> Option<&str> {
    let address = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .or_else(|| lower.starts_with("www.").then_some(lower))?;
    let site = address.split(['/', ':', '?', '#']).next()?;
    Some(site.strip_prefix("www.").unwrap_or(site))
}

fn has_vowel(word: &str) -> bool {
    word.chars()
        .any(|sign| matches!(sign.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

fn word(word: &str) -> String {
    if all_digits(word) {
        return if word.len() <= 2 {
            amount(word)
        } else {
            label(word)
        };
    }
    let lower = word.to_lowercase();
    if let Some(said) = term(&lower) {
        return said;
    }
    let letters = word.chars().all(|sign| sign.is_ascii_alphabetic());
    if let Some(one) = is_many(word) {
        return format!("{}'s", self::word(one));
    }
    let capitals = letters && word.chars().all(|sign| sign.is_ascii_uppercase());
    if capitals && word.len() >= 2 {
        return if word.len() >= 5 || STRESSED.contains(&word) {
            lower
        } else {
            spell(word)
        };
    }
    if letters && (2..=5).contains(&word.len()) && !has_vowel(word) && !VOWELLESS.contains(&&*lower)
    {
        return spell(word);
    }
    word.to_owned()
}

fn name(name: &str) -> String {
    if is_many(name).is_some() {
        return word(name);
    }
    let mut parts = Vec::new();
    for run in name.split(|sign: char| !sign.is_alphanumeric()) {
        let mut signs = run.char_indices().peekable();
        let Some((_, mut before)) = signs.next() else {
            continue;
        };
        let mut start = 0;
        while let Some((at, sign)) = signs.next() {
            if (before.is_lowercase() && sign.is_uppercase())
                || (before.is_alphabetic() && sign.is_ascii_digit())
                || (before.is_ascii_digit() && sign.is_alphabetic())
                || (before.is_uppercase()
                    && sign.is_uppercase()
                    && signs.peek().is_some_and(|(_, next)| next.is_lowercase()))
            {
                parts.push(word(&run[start..at]));
                start = at;
            }
            before = sign;
        }
        parts.push(word(&run[start..]));
    }
    parts.join(" ")
}

pub(super) fn file(text: &str) -> Option<String> {
    let (text, line) = match text.split_once(':') {
        Some((text, line)) => (text, Some(line.split(':').next().unwrap_or_default())),
        None => (text, None),
    };
    if line.is_some_and(|line| !all_digits(line)) {
        return None;
    }
    let (stem, ending) = text.rsplit_once('.')?;
    let lower = ending.to_ascii_lowercase();
    let ending = if has(WORD_ENDINGS, &lower) {
        lower.clone()
    } else if has(SPELLED_ENDINGS, &lower) {
        spell(&lower)
    } else {
        let (_, said) = OTHER_ENDINGS.iter().find(|(known, _)| *known == lower)?;
        (*said).to_owned()
    };
    let fits = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '_' | '-' | '.');
    if !stem.chars().all(fits) || (stem.is_empty() && lower != "env") {
        return None;
    }
    let stem = stem
        .split('.')
        .map(|part| {
            if part.chars().any(|sign| sign.is_ascii_lowercase()) {
                name(part)
            } else {
                name(&part.to_lowercase())
            }
        })
        .collect::<Vec<_>>()
        .join(" dot ");
    let mut said = format!("{stem} dot {ending}").trim().to_owned();
    if let Some(line) = line {
        said = format!("{said}, line {}", label(line));
    }
    Some(said)
}

pub(super) fn path(text: &str) -> Option<String> {
    if !text.contains('/') || text.contains("://") {
        return None;
    }
    let trimmed = text.trim_end_matches('/');
    let last = trimmed.rsplit('/').next()?;
    let deep = trimmed.matches('/').count() >= 2;
    if let Some(file) = file(last) {
        return Some(file);
    }
    let names = trimmed.split('/').all(|part| {
        part.chars()
            .all(|sign| sign.is_alphanumeric() || matches!(sign, '_' | '-' | '.' | '~'))
    });
    (names && (deep || begins_a_path(text)) && has_letter(last)).then(|| name(last))
}

fn has_letter(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

pub(super) fn pointed_letters(text: &str) -> Option<String> {
    let text = text.trim_end_matches('.');
    (text.contains('.')
        && text
            .split('.')
            .all(|letter| matches!(letter.as_bytes(), [sign] if sign.is_ascii_alphabetic())))
    .then(|| spell(&text.replace('.', "")))
}

pub(super) fn written(text: &str, code: bool) -> String {
    let text = text.trim_start_matches("--");
    let text = text.strip_prefix('@').unwrap_or(text);
    if let Some(owner) = text
        .strip_suffix("'s")
        .or_else(|| text.strip_suffix("\u{2019}s"))
        .filter(|owner| !owner.is_empty())
    {
        return format!("{}'s", written(owner, code));
    }
    if let Some(flag) = text
        .strip_prefix('-')
        .filter(|flag| flag.len() == 1 && has_letter(flag))
    {
        return format!("dash {flag}");
    }
    let joins = |sign: char| matches!(sign, '_' | '=' | '&' | '\\' | '#' | '$' | '%' | '^');
    let named = code
        || text.contains(joins)
        || text.contains("::")
        || text.chars().any(|sign| sign.is_ascii_digit())
        || text.chars().skip(1).any(char::is_uppercase) && text.chars().any(char::is_lowercase);
    if !named && text.chars().all(char::is_alphanumeric) {
        return word(text);
    }
    let mut parts = Vec::new();
    for (at, part) in text.split('.').enumerate() {
        if at > 0 && !part.is_empty() {
            parts.push("dot".to_owned());
        }
        for part in part.split_inclusive(['/', '@', '+']) {
            let link = part
                .chars()
                .next_back()
                .filter(|sign| matches!(sign, '/' | '@' | '+'));
            let part = part.trim_end_matches(['/', '@', '+']);
            if !part.is_empty() {
                parts.push(if named || !part.contains('-') {
                    if named { name(part) } else { word(part) }
                } else {
                    part.split('-').map(word).collect::<Vec<_>>().join("-")
                });
            }
            match link {
                Some('/') => parts.push("slash".to_owned()),
                Some('@') => parts.push("at".to_owned()),
                Some('+') => parts.push("plus".to_owned()),
                _ => {}
            }
        }
    }
    let mut said = String::new();
    let mut space = false;
    for sign in parts
        .into_iter()
        .flat_map(|part| part.into_chars().chain([' ']))
    {
        if sign == ' ' {
            space = !said.is_empty();
        } else if sign.is_alphanumeric() || matches!(sign, '\'' | '-') {
            if space {
                said.push(' ');
                space = false;
            }
            said.push(sign);
        }
    }
    said
}
