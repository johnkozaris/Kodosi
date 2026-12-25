//! What Kodosi says to a person, in the language of the device that shows it.

use std::{
    borrow::Cow,
    collections::HashMap,
    fmt,
    sync::{
        OnceLock,
        atomic::{AtomicU8, Ordering},
    },
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::SerializeMap};
use serde_json::{Map, Value};
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory as _};

const MOST_WRITTEN_OUT: usize = 8192;

#[macro_export]
macro_rules! text {
    ($words:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::text::Text::translated(
            concat!($words),
            vec![$((stringify!($name), $crate::text::Arg::from($value))),*],
        )
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Language {
    #[default]
    English,
    German,
    Greek,
    Spanish,
    French,
    Italian,
    Japanese,
    Korean,
    Chinese,
}

/// Each language with its tag and its words, in the order of `Language`. The code itself is English.
/// It is a static, because the compiler copies half a megabyte of words to each place that uses a const.
static LANGUAGES: [(Language, &str, &str); 9] = [
    (Language::English, "en", "{}"),
    (Language::German, "de", include_str!("../texts/de.json")),
    (Language::Greek, "el", include_str!("../texts/el.json")),
    (Language::Spanish, "es", include_str!("../texts/es.json")),
    (Language::French, "fr", include_str!("../texts/fr.json")),
    (Language::Italian, "it", include_str!("../texts/it.json")),
    (Language::Japanese, "ja", include_str!("../texts/ja.json")),
    (Language::Korean, "ko", include_str!("../texts/ko.json")),
    (
        Language::Chinese,
        "zh-Hans",
        include_str!("../texts/zh-Hans.json"),
    ),
];

impl Language {
    pub const fn tag(self) -> &'static str {
        LANGUAGES[self as usize].1
    }

    pub fn of(tag: &str) -> Self {
        let mut parts = tag.split(['-', '_']);
        let primary = parts.next().unwrap_or_default();
        let subtags: Vec<&str> = parts.collect();
        let is = |wanted: &[&str]| {
            subtags
                .iter()
                .any(|part| wanted.iter().any(|one| part.eq_ignore_ascii_case(one)))
        };
        if primary.eq_ignore_ascii_case("zh") && !is(&["Hans"]) && is(&["Hant", "TW", "HK", "MO"]) {
            return Self::English;
        }
        let known = LANGUAGES.iter().find(|(_, tag, _)| {
            let own = tag.split('-').next();
            own.is_some_and(|own| own.eq_ignore_ascii_case(primary))
        });
        known.map_or_default(|(language, ..)| *language)
    }

    fn table(self) -> &'static HashMap<String, String> {
        static TABLES: [OnceLock<HashMap<String, String>>; 9] = [const { OnceLock::new() }; 9];
        let (_, _, words) = LANGUAGES[self as usize];
        TABLES[self as usize].get_or_init(|| serde_json::from_str(words).unwrap_or_default())
    }
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);

pub fn set_language(language: Language) {
    LANGUAGE.store(language as u8, Ordering::Relaxed);
}

pub fn language() -> Language {
    LANGUAGES[usize::from(LANGUAGE.load(Ordering::Relaxed))].0
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Text {
    words: Cow<'static, str>,
    args: Vec<(Cow<'static, str>, Arg)>,
    translated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Arg {
    Words(String),
    Text(Text),
}

impl Text {
    pub fn translated(words: &'static str, args: Vec<(&'static str, Arg)>) -> Self {
        Self {
            words: Cow::Borrowed(words),
            args: args
                .into_iter()
                .map(|(name, value)| (Cow::Borrowed(name), value))
                .collect(),
            translated: true,
        }
    }

    pub fn plain(words: impl Into<Cow<'static, str>>) -> Self {
        Self {
            words: words.into(),
            args: Vec::new(),
            translated: false,
        }
    }

    /// Words of the person or an agent, the same in every language.
    pub fn verbatim(words: impl Into<Arg>) -> Self {
        Self::translated("{words}", vec![("words", words.into())])
    }

    pub fn words(&self) -> &str {
        &self.words
    }

    pub fn in_language(&self, language: Language) -> String {
        if !self.translated {
            return match language {
                Language::English => self.words.to_string(),
                _ => format!(
                    "{} ({})",
                    text!("Kodosi had an error.").in_language(language),
                    self.words
                ),
            };
        }
        let words = language.table().get(self.words.as_ref());
        let words = words.map_or(self.words.as_ref(), String::as_str);
        fill(words, &self.args, language)
    }

    /// Reads what `serialize` writes, and nothing that only looks like it.
    fn from_object(object: &Map<String, Value>) -> Option<Self> {
        let words = |key: &str| object.get(key)?.as_str().map(str::to_owned);
        if object.len() == 1
            && let Some(fault) = words("$fault")
        {
            return Some(Self::plain(fault));
        }
        let args = match object.get("args") {
            None if object.len() == 1 => Vec::new(),
            Some(Value::Object(args)) if object.len() == 2 => args
                .iter()
                .map(|(name, value)| Some((Cow::Owned(name.clone()), Arg::from_value(value)?)))
                .collect::<Option<_>>()?,
            _ => return None,
        };
        Some(Self {
            words: Cow::Owned(words("$text")?),
            args,
            translated: true,
        })
    }
}

const MOST_FILLED: usize = 8 * 1024;

fn fill(words: &str, args: &[(Cow<'static, str>, Arg)], language: Language) -> String {
    let mut values: Vec<Option<String>> = vec![None; args.len()];
    let mut filled = String::with_capacity(words.len());
    let mut rest = words;
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let named = after.split_once('}').and_then(|(name, next)| {
            let index = args.iter().position(|(own, _)| own == name)?;
            Some((index, next))
        });
        if let Some((index, next)) = named {
            let value = values[index].get_or_insert_with(|| match &args[index].1 {
                Arg::Words(value) => value.clone(),
                Arg::Text(value) if !value.translated => value.words.to_string(),
                Arg::Text(value) => value.in_language(language),
            });
            filled.push_str(value);
            rest = next;
        } else {
            filled.push('{');
            rest = after;
        }
        if filled.len() > MOST_FILLED {
            return cut(filled, MOST_FILLED);
        }
    }
    filled.push_str(rest);
    cut(filled, MOST_FILLED)
}

fn cut(mut words: String, most: usize) -> String {
    words.truncate(words.floor_char_boundary(most));
    words
}

/// A letter that nobody sees, or that changes how the ones beside it look.
pub(crate) fn is_hidden(letter: char) -> bool {
    matches!(
        letter.general_category(),
        GeneralCategory::Control
            | GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
    )
}

/// Words for one line of an app, with nothing hidden in them.
pub(crate) fn is_display_text(text: &str, max_chars: usize) -> bool {
    !text.is_empty() && text.chars().count() <= max_chars && !text.chars().any(is_hidden)
}

pub(crate) fn display_text(text: &str, max_chars: usize) -> Option<String> {
    let text = text
        .chars()
        .filter(|character| !is_hidden(*character))
        .take(max_chars)
        .collect::<String>();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The hidden letters by their numbers, so that a person sees them.
pub(crate) fn written_out(words: &str) -> String {
    let written = |letter: char| {
        if is_hidden(letter) {
            format!("\\u{{{:X}}}", u32::from(letter))
        } else {
            letter.to_string()
        }
    };
    words.chars().take(MOST_WRITTEN_OUT).map(written).collect()
}

#[cfg(feature = "host")]
pub(crate) fn without_escapes(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            plain.push(letter);
            continue;
        }
        match letters.next() {
            Some('[') => {
                for code in letters.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&code) {
                        break;
                    }
                }
            }
            Some(']' | 'P' | '_' | '^') => {
                while let Some(code) = letters.next() {
                    if code == '\u{7}' || (code == '\u{1b}' && letters.next_if_eq(&'\\').is_some())
                    {
                        break;
                    }
                }
            }
            Some(code) if ('\u{20}'..='\u{2f}').contains(&code) => {
                letters.next();
            }
            _ => {}
        }
    }
    plain
}

pub(crate) fn escape_html(words: &str) -> String {
    let mut escaped = String::with_capacity(words.len());
    for character in words.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

pub fn render(value: &mut Value, language: Language) {
    match value {
        Value::Object(object) => match Text::from_object(object) {
            Some(text) => *value = Value::String(text.in_language(language)),
            None => object.values_mut().for_each(|item| render(item, language)),
        },
        Value::Array(items) => items.iter_mut().for_each(|item| render(item, language)),
        _ => {}
    }
}

/// The same for a chat's frame, which can hold a long conversation. Only its texts are read and written again.
pub fn rendered(frame: &str, language: Language) -> String {
    // Inside the words of a conversation the quotes are escaped, so this is always the key of a text.
    const KEY: &str = "\"$text\"";
    let mut shown = String::with_capacity(frame.len());
    let mut rest = frame;
    while let Some(key) = rest.find(KEY) {
        let text = rest[..key].rfind('{').and_then(|start| {
            let mut texts = serde_json::Deserializer::from_str(&rest[start..]).into_iter::<Text>();
            let words = texts.next()?.ok()?.in_language(language);
            Some((start, words, start + texts.byte_offset()))
        });
        if let Some((start, words, end)) = text {
            shown.push_str(&rest[..start]);
            shown.push_str(&Value::String(words).to_string());
            rest = &rest[end..];
        } else {
            let (look_alike, after) = rest.split_at(key + KEY.len());
            shown.push_str(look_alike);
            rest = after;
        }
    }
    shown + rest
}

impl fmt::Display for Text {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.in_language(Language::English))
    }
}

impl Arg {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::String(words) => Some(Self::Words(words.clone())),
            Value::Object(object) => Text::from_object(object).map(Self::Text),
            _ => None,
        }
    }
}

impl From<Text> for Arg {
    fn from(text: Text) -> Self {
        Self::Text(text)
    }
}

impl From<&Text> for Arg {
    fn from(text: &Text) -> Self {
        Self::Text(text.clone())
    }
}

macro_rules! words {
    ($($value:ty),*) => {$(
        impl From<$value> for Arg {
            fn from(value: $value) -> Self {
                Self::Words(value.to_string())
            }
        }
    )*};
}
words!(String, &String, &str, &&str, u8, u16, u32, u64, usize);

impl Serialize for Text {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(if self.translated { 2 } else { 1 }))?;
        if !self.translated {
            map.serialize_entry("$fault", &self.words)?;
            return map.end();
        }
        map.serialize_entry("$text", &self.words)?;
        let args: Map<String, Value> = self
            .args
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Arg::Words(words) => Value::String(words.clone()),
                    Arg::Text(text) if !text.translated => Value::String(text.words.to_string()),
                    Arg::Text(text) => serde_json::to_value(text).unwrap_or_default(),
                };
                (name.to_string(), value)
            })
            .collect();
        map.serialize_entry("args", &args)?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for Text {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = match Value::deserialize(deserializer)? {
            Value::String(words) => Some(Self::plain(words)),
            Value::Object(object) => Self::from_object(&object),
            _ => None,
        };
        text.ok_or_else(|| D::Error::custom("words must be text"))
    }
}

impl specta::Type for Text {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        <String as specta::Type>::definition(types)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_that_only_looks_like_a_text_stays_as_it_is() {
        let data = serde_json::json!({"cells":[
            {"$text":"A1","style":"bold"},
            {"$fault":{"code":7}},
            {"$text":"B1","args":"none"},
            {"$text":"C1","args":{"n":[1]}},
        ]});
        let mut rendered = data.clone();
        render(&mut rendered, Language::German);
        assert_eq!(rendered, data);
    }

    #[test]
    fn a_chat_says_its_steps_in_the_language_of_the_device_and_keeps_every_other_word() {
        let said = r#"{"$text":"ran {what}","args":{"what":"ls"}} "$text" Größe"#;
        let command = text!("ran {what}", what = "echo \"{$text}\"");
        let frame = serde_json::json!({
            "cell":{"$text":"A1","style":"bold"},
            "items":[{"text":said},{"words":command,"output":said},{"words":text!("ran")}],
        });
        for json in [
            frame.to_string(),
            serde_json::to_string_pretty(&frame).unwrap(),
        ] {
            let shown: Value = serde_json::from_str(&rendered(&json, Language::German)).unwrap();
            let mut whole = frame.clone();
            render(&mut whole, Language::German);
            assert_eq!(shown, whole);
            assert_eq!(shown["items"][0]["text"], said);
            assert_ne!(shown["items"][1]["words"], command.to_string());
        }
    }

    #[test]
    fn a_text_from_another_computer_cannot_grow_without_end() {
        let template = "{a}".repeat(1000);
        let mut text = serde_json::json!({"$text": template, "args": {"a": "word"}});
        for _ in 0..10 {
            text = serde_json::json!({"$text": template, "args": {"a": text}});
        }
        let mut event = serde_json::json!({"message": text});
        render(&mut event, Language::English);
        assert!(event["message"].as_str().unwrap().len() <= MOST_FILLED);
    }
}
