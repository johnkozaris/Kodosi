//! How the contract file says a shape in short: a field with `?` can be left out, `'word'` is that word,
//! `[x]` is a list of x, and a capital name is described once under `types`.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use super::shapes::Names;

fn brief(shape: &Value, names: &Names) -> Value {
    let known = names.borrow().get(&shape.to_string()).cloned();
    let name = known.and_then(|(name, _)| name);
    name.map_or_else(|| shown(shape, names), |name| json!(name))
}

pub(super) fn shown(shape: &Value, names: &Names) -> Value {
    if let Some(word) = shape["const"].as_str() {
        return json!(format!("'{word}'"));
    }
    if let Some(choice) = shape["anyOf"].as_array() {
        return match brief(&choice[0], names) {
            Value::String(words) => json!(format!("{words} | null")),
            other => json!({"orNull":other}),
        };
    }
    if let Some(variants) = shape["oneOf"].as_array() {
        return choices(variants, names);
    }
    match shape["type"].as_str() {
        Some("array") => match brief(&shape["items"], names) {
            Value::String(words) => json!(format!("[{words}]")),
            other => json!([other]),
        },
        Some("object") => fields_of(shape, None, names),
        Some("integer") => shape["format"].clone(),
        _ => shape["type"].clone(),
    }
}

fn choices(variants: &[Value], names: &Names) -> Value {
    let words = variants
        .iter()
        .map(|variant| variant["const"].as_str().map(|word| format!("'{word}'")))
        .collect::<Option<Vec<_>>>();
    if let Some(words) = words {
        return json!(words.join(" | "));
    }
    let first = variants[0]["properties"].as_object().into_iter().flatten();
    let tag = first.map(|(name, _)| name.as_str()).find(|tag| {
        let mut seen = BTreeSet::new();
        variants
            .iter()
            .all(|variant| word(variant, tag).is_some_and(|word| seen.insert(word)))
    });
    let Some(tag) = tag else {
        return json!({"oneOf":variants.iter().map(|variant| brief(variant, names)).collect::<Vec<_>>()});
    };
    let by_word = variants.iter().filter_map(|variant| {
        let fields = match variant["oneOf"].as_array() {
            Some(parts) => split(parts, tag, names),
            None => fields_of(variant, Some(tag), names),
        };
        Some((word(variant, tag)?.to_owned(), fields))
    });
    json!({format!("by {tag}"):by_word.collect::<Map<_, _>>()})
}

/// The word of a variant under its tag. One that splits further has the same word in each part.
fn word<'a>(variant: &'a Value, tag: &str) -> Option<&'a str> {
    let Some(parts) = variant["oneOf"].as_array() else {
        return variant["properties"][tag]["const"].as_str();
    };
    let first = word(parts.first()?, tag);
    first.filter(|_| parts.iter().all(|part| word(part, tag) == first))
}

/// A variant that splits further: what all its parts have, once, and then each part.
fn split(parts: &[Value], tag: &str, names: &Names) -> Value {
    let mut parts = parts.to_vec();
    let first = parts[0]["properties"].as_object().cloned();
    let mut common = Map::new();
    for (name, field) in first.into_iter().flatten().filter(|(name, _)| name != tag) {
        if parts.iter().all(|part| part["properties"][&name] == field) {
            common.insert(name, brief(&field, names));
        }
    }
    for part in &mut parts {
        if let Some(fields) = part["properties"].as_object_mut() {
            fields.retain(|name, _| name != tag && !common.contains_key(name));
        }
    }
    if let Value::Object(each) = choices(&parts, names) {
        common.extend(each);
    }
    common.into()
}

pub(super) fn fields_of(shape: &Value, tag: Option<&str>, names: &Names) -> Value {
    let required = shape["required"].as_array();
    let needed = |name: &str| required.is_some_and(|names| names.iter().any(|own| own == name));
    let fields = shape["properties"].as_object().into_iter().flatten();
    fields
        .filter(|(name, _)| Some(name.as_str()) != tag)
        .map(|(name, field)| {
            let mark = if needed(name) { "" } else { "?" };
            (format!("{name}{mark}"), brief(field, names))
        })
        .collect::<Map<_, _>>()
        .into()
}

/// One line for what fits on one, so a changed field shows as one changed line.
pub(super) fn write(value: &Value, indent: usize, out: &mut String) {
    let line = value.to_string();
    let inner = " ".repeat(indent + 2);
    match value {
        Value::Object(fields) if indent == 0 || line.len() + indent > 116 => {
            out.push('{');
            for (index, (name, field)) in fields.iter().enumerate() {
                out.push_str(if index == 0 { "\n" } else { ",\n" });
                out.push_str(&format!("{inner}{}: ", json!(name)));
                write(field, indent + 2, out);
            }
            out.push_str(&format!("\n{}}}", " ".repeat(indent)));
        }
        Value::Array(items) if line.len() + indent > 116 => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                out.push_str(if index == 0 { "\n" } else { ",\n" });
                out.push_str(&inner);
                write(item, indent + 2, out);
            }
            out.push_str(&format!("\n{}]", " ".repeat(indent)));
        }
        _ => out.push_str(&line),
    }
}
