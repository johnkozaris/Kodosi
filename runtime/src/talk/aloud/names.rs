//! Names of files, code and short forms as words.

use super::numbers::*;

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
    let said = letters.chars().map(|sign| match sign {
        '0'..='9' => each_digit(sign.encode_utf8(&mut [0; 4])),
        _ => sign.to_ascii_uppercase().to_string(),
    });
    said.collect::<Vec<_>>().join(" ")
}

/// How a short form is said, if the text is one.
pub(super) fn term(text: &str) -> Option<String> {
    let lower = text.to_lowercase();
    if has(LETTERS, &lower) {
        return Some(spell(&lower));
    }
    let known = TERMS.iter().find(|(term, _)| *term == lower);
    known.map(|(_, said)| (*said).to_owned())
}

fn name_parts(name: &str) -> Vec<String> {
    let signs: Vec<char> = name.chars().collect();
    let mut parts = Vec::new();
    let mut part = String::new();
    for (at, sign) in signs.iter().copied().enumerate() {
        if !sign.is_alphanumeric() {
            if !part.is_empty() {
                parts.push(std::mem::take(&mut part));
            }
            continue;
        }
        let before = at.checked_sub(1).and_then(|at| signs.get(at)).copied();
        let after = signs.get(at + 1).copied();
        let starts = before.is_some_and(|before| {
            (before.is_lowercase() && sign.is_uppercase())
                || (before.is_alphabetic() && sign.is_ascii_digit())
                || (before.is_ascii_digit() && sign.is_alphabetic())
                || (before.is_uppercase()
                    && sign.is_uppercase()
                    && after.is_some_and(char::is_lowercase))
        });
        if starts && !part.is_empty() {
            parts.push(std::mem::take(&mut part));
        }
        part.push(sign);
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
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
    if let Some(said) = term(word) {
        return said;
    }
    let lower = word.to_lowercase();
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
    name_parts(name)
        .iter()
        .map(|part| word(part))
        .collect::<Vec<_>>()
        .join(" ")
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
    let rooted = ["/", "./", "../", "~/"]
        .iter()
        .any(|start| text.starts_with(start));
    let deep = trimmed.matches('/').count() >= 2;
    if let Some(file) = file(last) {
        return Some(file);
    }
    let names = trimmed.split('/').all(|part| {
        part.chars()
            .all(|sign| sign.is_alphanumeric() || matches!(sign, '_' | '-' | '.' | '~'))
    });
    (names && (rooted || deep) && has_letter(last)).then(|| name(last))
}

fn has_letter(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

pub(super) fn pointed_letters(text: &str) -> Option<String> {
    let letters: Vec<&str> = text.trim_end_matches('.').split('.').collect();
    let single =
        |letter: &&str| letter.len() == 1 && letter.chars().all(|sign| sign.is_ascii_alphabetic());
    (letters.len() >= 2 && letters.iter().all(single)).then(|| spell(&letters.concat()))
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
    parts
        .join(" ")
        .chars()
        .filter(|sign| sign.is_alphanumeric() || matches!(sign, ' ' | '\'' | '-'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
