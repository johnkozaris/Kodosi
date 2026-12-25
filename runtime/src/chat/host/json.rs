//! Reads the JSON of agents and their links. What is not there is empty.

use serde_json::Value;

use super::{MOST_TARGET, cut::start_of};

pub(super) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

pub(super) fn number(value: &Value, key: &str) -> u64 {
    value[key].as_u64().unwrap_or_default()
}

pub(super) fn words(value: &Value, key: &str) -> Option<String> {
    Some(text(value, key))
        .filter(|words| !words.is_empty())
        .map(|words| start_of(words, MOST_TARGET).to_owned())
}

pub(super) fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> + use<'a> {
    value[key].as_array().into_iter().flatten()
}

/// The parts of a list that are of one type.
pub(super) fn parts<'a>(
    value: &'a Value,
    key: &str,
    kind: &'static str,
) -> impl Iterator<Item = &'a Value> + use<'a> {
    list(value, key).filter(move |part| text(part, "type") == kind)
}

/// What the texts among these parts say.
pub(super) fn said_in(value: &Value, key: &str) -> String {
    let said = parts(value, key, "text").map(|part| text(part, "text"));
    said.collect::<Vec<_>>().join("\n")
}
