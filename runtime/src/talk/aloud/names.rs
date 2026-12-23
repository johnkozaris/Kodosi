//! Names of files, code and short forms as words.

use super::numbers::*;

pub(super) const ENDINGS: [(&str, &str); 14] = [
    ("json", "jason"),
    ("toml", "toml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("lock", "lock"),
    ("env", "env"),
    ("swift", "swift"),
    ("gradle", "gradle"),
    ("log", "log"),
    ("zip", "zip"),
    ("txt", "text"),
    ("plist", "P list"),
    ("proto", "proto"),
    ("go", "go"),
];

pub(super) const SPELLED_ENDINGS: [&str; 38] = [
    "rs", "md", "ts", "tsx", "js", "jsx", "mjs", "py", "kt", "kts", "c", "h", "cpp", "hpp", "cs",
    "rb", "sh", "zsh", "html", "css", "xml", "sql", "png", "jpg", "svg", "pdf", "docx", "xlsx",
    "pptx", "csv", "wav", "mp3", "mp4", "onnx", "gguf", "gz", "tar", "qml",
];

pub(super) const TERMS: [(&str, &str); 82] = [
    ("ctrl", "control"),
    ("cmd", "command"),
    ("esc", "escape"),
    ("utc", "U T C"),
    ("ai", "A I"),
    ("api", "A P I"),
    ("apis", "A P I's"),
    ("aws", "A W S"),
    ("cd", "C D"),
    ("ci", "C I"),
    ("cli", "C L I"),
    ("cpu", "C P U"),
    ("css", "C S S"),
    ("db", "D B"),
    ("dns", "D N S"),
    ("e2e", "end to end"),
    ("ffi", "F F I"),
    ("gpu", "G P U"),
    ("html", "H T M L"),
    ("http", "H T T P"),
    ("https", "H T T P S"),
    ("id", "I D"),
    ("ide", "I D E"),
    ("ids", "I D's"),
    ("ios", "I O S"),
    ("ip", "I P"),
    ("ipados", "I pad O S"),
    ("js", "J S"),
    ("json", "jason"),
    ("jwt", "J W T"),
    ("llm", "L L M"),
    ("llms", "L L M's"),
    ("macos", "mac O S"),
    ("mcp", "M C P"),
    ("ml", "M L"),
    ("npm", "N P M"),
    ("oauth", "O auth"),
    ("ok", "okay"),
    ("os", "O S"),
    ("pdf", "P D F"),
    ("pr", "P R"),
    ("prs", "P R's"),
    ("pty", "P T Y"),
    ("qa", "Q A"),
    ("sdk", "S D K"),
    ("sql", "sequel"),
    ("ssh", "S S H"),
    ("ssl", "S S L"),
    ("stt", "S T T"),
    ("tcp", "T C P"),
    ("tls", "T L S"),
    ("ts", "T S"),
    ("tts", "T T S"),
    ("udp", "U D P"),
    ("ui", "U I"),
    ("url", "U R L"),
    ("urls", "U R L's"),
    ("usb", "U S B"),
    ("utf", "U T F"),
    ("ux", "U X"),
    ("vm", "V M"),
    ("vms", "V M's"),
    ("vpn", "V P N"),
    ("wip", "W I P"),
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
    ("am", "A M"),
    ("pm", "P M"),
    ("approx.", "approximately"),
    ("no.", "number"),
    ("24/7", "twenty-four seven"),
    ("wifi", "wifi"),
];

pub(super) const STRESSED: [&str; 44] = [
    "A", "ADD", "ALL", "AN", "AND", "ANY", "AS", "AT", "BUG", "BY", "DO", "DONE", "END", "FAIL",
    "FIX", "FOR", "GET", "GO", "HEAD", "I", "IF", "IN", "IS", "IT", "MAIN", "MUST", "NEW", "NO",
    "NONE", "NOT", "NOTE", "NULL", "OF", "OFF", "ON", "ONLY", "OR", "OUT", "PASS", "RUN", "STOP",
    "THE", "TODO", "TRUE",
];

pub(super) const VOWELLESS: [&str; 16] = [
    "hmm", "mm", "mhm", "shh", "psst", "nth", "brr", "tsk", "pfft", "grr", "mr", "mrs", "ms", "dr",
    "jr", "sr",
];

pub(super) const SPELLED: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];

pub(super) fn spell(letters: &str) -> String {
    letters
        .chars()
        .map(|sign| match sign {
            'a'..='z' | 'A'..='Z' => {
                SPELLED[usize::from(sign.to_ascii_uppercase() as u8 - b'A')].to_owned()
            }
            '0'..='9' => ONES[usize::from(sign as u8 - b'0')].to_owned(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn name_parts(name: &str) -> Vec<String> {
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

pub(super) fn is_many(word: &str) -> Option<&str> {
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

pub(super) fn has_vowel(word: &str) -> bool {
    word.chars()
        .any(|sign| matches!(sign.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

pub(super) fn word(word: &str) -> String {
    if all_digits(word) {
        return if word.len() <= 2 {
            amount(word)
        } else {
            label(word)
        };
    }
    let lower = word.to_lowercase();
    if let Some((_, said)) = TERMS.iter().find(|(term, _)| *term == lower) {
        return (*said).to_owned();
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

pub(super) fn name(name: &str) -> String {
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
    let ending = ENDINGS
        .iter()
        .find(|(known, _)| *known == lower)
        .map(|(_, said)| (*said).to_owned())
        .or_else(|| SPELLED_ENDINGS.contains(&&*lower).then(|| spell(&lower)))?;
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

pub(super) fn has_letter(text: &str) -> bool {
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
