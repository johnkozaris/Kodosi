//! Writes the contract file between the engine and the apps from the types of the engine.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use kodosi_runtime::{Error, Result, pipe, protocol};
use serde_json::{Map, Value, json};
use specta::{
    Type, Types,
    datatype::{Attributes, DataType, Fields, NamedReferenceType, Primitive, Reference},
};

#[derive(Clone, Copy, PartialEq)]
enum Direction {
    Input,
    Output,
}

/// The named types by what they look like on the wire. Types that look the same have no name here.
type Names = RefCell<BTreeMap<String, (Option<String>, Value)>>;

struct Shapes<'a> {
    types: Types,
    direction: Direction,
    names: &'a Names,
}

fn schema<T: Type>(direction: Direction, names: &Names) -> Result<Value> {
    let mut types = Types::default();
    let definition = T::definition(&mut types);
    Shapes {
        types,
        direction,
        names,
    }
    .describe(&definition, 0)
}

impl Shapes<'_> {
    fn describe(&self, ty: &DataType, depth: usize) -> Result<Value> {
        if depth > 48 {
            return Err(invalid("recursive protocol type exceeds depth limit"));
        }
        match ty {
            DataType::Primitive(primitive) => Ok(match primitive {
                Primitive::str | Primitive::char => json!({"type":"string"}),
                Primitive::bool => json!({"type":"boolean"}),
                Primitive::f16 | Primitive::f32 | Primitive::f64 | Primitive::f128 => {
                    json!({"type":"number"})
                }
                other => json!({"type":"integer", "format":format!("{other:?}")}),
            }),
            DataType::Nullable(inner) => {
                Ok(json!({"anyOf":[self.describe(inner, depth + 1)?, {"type":"null"}]}))
            }
            DataType::List(list) => {
                Ok(json!({"type":"array", "items":self.describe(&list.ty, depth + 1)?}))
            }
            DataType::Struct(structure) => self.fields(
                &structure.fields,
                &structure.attributes,
                "serde:container:rename_all_serialize",
                depth + 1,
            ),
            DataType::Enum(value) => self.enumeration(value, depth),
            DataType::Reference(Reference::Named(reference)) => match &reference.inner {
                NamedReferenceType::Inline { dt, .. } => self.describe(dt, depth + 1),
                NamedReferenceType::Reference { .. } => {
                    let named = self.types.get(reference);
                    let resolved = named.and_then(|named| named.ty.as_ref());
                    let (Some(named), Some(resolved)) = (named, resolved) else {
                        return Err(invalid("unresolved protocol type"));
                    };
                    let shape = self.describe(resolved, depth + 1)?;
                    self.name(&named.name, &shape)?;
                    Ok(shape)
                }
                NamedReferenceType::Recursive(_) => Err(invalid("unresolved protocol type")),
            },
            other => Err(invalid(format!("unsupported protocol type: {other:?}"))),
        }
    }

    /// A type that takes and gives different fields has one name for each direction.
    fn name(&self, name: &str, shape: &Value) -> Result<()> {
        if shape.get("properties").or(shape.get("oneOf")).is_none() {
            return Ok(());
        }
        let mut names = self.names.borrow_mut();
        let input = format!("{name}Input");
        if let Some((known, _)) = names.get_mut(&shape.to_string()) {
            known.take_if(|known| known != name && *known != input);
            return Ok(());
        }
        let taken = |name: &str| {
            let mut known = names.values().filter_map(|(known, _)| known.as_deref());
            known.any(|known| known == name)
        };
        let own = match self.direction {
            Direction::Input if taken(name) => input,
            _ => name.to_owned(),
        };
        if taken(&own) {
            return Err(invalid(format!("two protocol types are named {own}")));
        }
        names.insert(shape.to_string(), (Some(own), shape.clone()));
        Ok(())
    }

    fn enumeration(&self, enumeration: &specta::datatype::Enum, depth: usize) -> Result<Value> {
        let tag = attribute(&enumeration.attributes, "serde:container:tag");
        let content = attribute(&enumeration.attributes, "serde:container:content");
        let untagged = flag(&enumeration.attributes, "serde:container:untagged");
        let mut variants = Vec::new();
        for (name, variant) in &enumeration.variants {
            if variant.skip || flag(&variant.attributes, "serde:variant:skip_serializing") {
                continue;
            }
            let wire = attribute(&variant.attributes, "serde:variant:rename_serialize")
                .map_or_else(
                    || {
                        rename(
                            name,
                            attribute(
                                &enumeration.attributes,
                                "serde:container:rename_all_serialize",
                            ),
                            true,
                        )
                    },
                    |name| Ok(name.to_owned()),
                )?;
            let rename_fields =
                attribute(&variant.attributes, "serde:variant:rename_all_serialize").or_else(
                    || {
                        attribute(
                            &enumeration.attributes,
                            "serde:container:rename_all_fields_serialize",
                        )
                    },
                );
            let mut attributes = variant.attributes.clone();
            if let Some(rule) = rename_fields {
                attributes.insert("wire:fields", rule.to_owned());
            }
            let payload = self.fields(&variant.fields, &attributes, "wire:fields", depth + 1)?;
            let empty = matches!(variant.fields, Fields::Unit);
            variants.push(if untagged {
                payload
            } else if let Some(tag) = tag {
                let tagged = object(
                    [(tag.to_owned(), json!({"const":wire}))],
                    vec![tag.to_owned()],
                );
                match content {
                    _ if empty => tagged,
                    Some(content) => merge(
                        tagged,
                        object([(content.to_owned(), payload)], vec![content.to_owned()]),
                    )?,
                    None => merge(tagged, payload)?,
                }
            } else if empty {
                json!({"const":wire})
            } else {
                object([(wire.clone(), payload)], vec![wire])
            });
        }
        if variants.is_empty() {
            return Err(invalid("protocol enum has no variants"));
        }
        Ok(json!({"oneOf":variants}))
    }

    fn fields(
        &self,
        fields: &Fields,
        attributes: &Attributes,
        rename_key: &str,
        depth: usize,
    ) -> Result<Value> {
        match fields {
            Fields::Unit => Ok(json!({"type":"null"})),
            Fields::Named(named) => {
                let mut base = object([], Vec::new());
                for (name, field) in &named.fields {
                    let Some(ty) = &field.ty else {
                        continue;
                    };
                    if flag(&field.attributes, "serde:field:skip_serializing") {
                        continue;
                    }
                    let described = self.describe(ty, depth + 1)?;
                    if flag(&field.attributes, "serde:field:flatten") {
                        base = merge(base, described)?;
                        continue;
                    }
                    let name = attribute(&field.attributes, "serde:field:rename_serialize")
                        .map_or_else(
                            || rename(name, attribute(attributes, rename_key), false),
                            |name| Ok(name.to_owned()),
                        )?;
                    let optional = field.optional
                        || match self.direction {
                            Direction::Input => {
                                flag(&field.attributes, "serde:field:default")
                                    || (matches!(ty, DataType::Nullable(_))
                                        && !flag(
                                            &field.attributes,
                                            "serde:field:has_deserialize_with",
                                        ))
                            }
                            Direction::Output => {
                                attribute(&field.attributes, "serde:field:skip_serializing_if")
                                    .is_some()
                            }
                        };
                    let required = if optional {
                        Vec::new()
                    } else {
                        vec![name.clone()]
                    };
                    base = merge(base, object([(name, described)], required))?;
                }
                Ok(base)
            }
            Fields::Unnamed(unnamed) => {
                let types = unnamed
                    .fields
                    .iter()
                    .filter_map(|field| field.ty.as_ref())
                    .map(|ty| self.describe(ty, depth + 1))
                    .collect::<Result<Vec<_>>>()?;
                match types.as_slice() {
                    [only] => Ok(only.clone()),
                    _ => Err(invalid("protocol tuple layout is unsupported")),
                }
            }
        }
    }
}

fn object(fields: impl IntoIterator<Item = (String, Value)>, required: Vec<String>) -> Value {
    let required = Value::Array(required.into_iter().map(Value::String).collect());
    json!({"type":"object", "properties":fields.into_iter().collect::<Map<_, _>>(), "required":required, "additionalProperties":false})
}

/// One object with the fields of both. What has a choice keeps it, with the other fields in each case.
fn merge(mut left: Value, mut right: Value) -> Result<Value> {
    if let Value::Array(variants) = left["oneOf"].take() {
        let merged = variants
            .into_iter()
            .map(|variant| merge(variant, right.clone()));
        return Ok(json!({"oneOf":merged.collect::<Result<Vec<_>>>()?}));
    }
    if let Value::Array(variants) = right["oneOf"].take() {
        let merged = variants
            .into_iter()
            .map(|variant| merge(left.clone(), variant));
        return Ok(json!({"oneOf":merged.collect::<Result<Vec<_>>>()?}));
    }
    let mut parts = |name: &str| (left[name].take(), right[name].take());
    let (
        (Value::Object(mut properties), Value::Object(others)),
        (Value::Array(mut required), Value::Array(needed)),
    ) = (parts("properties"), parts("required"))
    else {
        return Err(invalid("flatten requires object fields"));
    };
    for (name, value) in others {
        if properties.insert(name.clone(), value).is_some() {
            return Err(invalid(format!("duplicate flattened field {name}")));
        }
    }
    required.extend(needed);
    Ok(
        json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false}),
    )
}

fn attribute<'a>(attributes: &'a Attributes, key: &str) -> Option<&'a str> {
    attributes.get_as::<String>(key).map(String::as_str)
}

fn flag(attributes: &Attributes, key: &str) -> bool {
    attributes.get_as::<bool>(key).copied().unwrap_or(false)
}

fn rename(name: &str, rule: Option<&str>, variant: bool) -> Result<String> {
    match rule {
        None => Ok(name.to_owned()),
        Some("lowercase") => Ok(name.to_ascii_lowercase()),
        Some("snake_case") if variant => {
            let mut result = String::new();
            for ch in name.chars() {
                if ch.is_ascii_uppercase() && !result.is_empty() {
                    result.push('_');
                }
                result.push(ch.to_ascii_lowercase());
            }
            Ok(result)
        }
        Some("camelCase") if variant => {
            let mut chars = name.chars();
            let mut result = chars
                .next()
                .map_or_default(|first| first.to_ascii_lowercase().to_string());
            result.extend(chars);
            Ok(result)
        }
        Some("camelCase") => {
            let mut upper = false;
            let mut result = String::new();
            for ch in name.chars() {
                if ch == '_' {
                    upper = true;
                } else if upper {
                    result.push(ch.to_ascii_uppercase());
                    upper = false;
                } else {
                    result.push(ch);
                }
            }
            Ok(result)
        }
        Some(other) => Err(invalid(format!("unsupported serde rename rule {other}"))),
    }
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

/// The contract file in short: a field with `?` can be left out, `'word'` is that word,
/// `[x]` is a list of x, and a capital name is described once under `types`.
fn brief(shape: &Value, names: &Names) -> Value {
    let known = names.borrow().get(&shape.to_string()).cloned();
    let name = known.and_then(|(name, _)| name);
    name.map_or_else(|| shown(shape, names), |name| json!(name))
}

fn shown(shape: &Value, names: &Names) -> Value {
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

fn fields_of(shape: &Value, tag: Option<&str>, names: &Names) -> Value {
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
fn write(value: &Value, indent: usize, out: &mut String) {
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

/// The fields that every message of a kind has around its own.
fn envelope(around: &Value, body: &Value, names: &Names) -> Value {
    let (mut around, body) = (around["oneOf"][0].clone(), &body["oneOf"][0]);
    if let Some(fields) = around["properties"].as_object_mut() {
        fields.retain(|name, _| body["properties"].get(name).is_none());
    }
    fields_of(&around, None, names)
}

fn rendered() -> Result<String> {
    use kodosi_runtime::{chat, terminal};
    let names = Names::default();
    let part = |shape: Result<Value>| {
        shape.inspect(|shape| drop(names.borrow_mut().remove(&shape.to_string())))
    };
    let event = part(schema::<protocol::Event>(Direction::Output, &names))?;
    let events = part(schema::<protocol::EventBody>(Direction::Output, &names))?;
    let frames = part(schema::<chat::ChatFrame>(Direction::Output, &names))?;
    let command = part(schema::<protocol::CommandEnvelope>(
        Direction::Input,
        &names,
    ))?;
    let commands = part(schema::<protocol::Command>(Direction::Input, &names))?;
    let requests = part(schema::<chat::ChatRequest>(Direction::Input, &names))?;
    let named = names.borrow().values().cloned().collect::<Vec<_>>();
    let mut types = named
        .iter()
        .filter_map(|(name, shape)| Some((name.clone()?, shown(shape, &names))))
        .collect::<Map<_, _>>();
    // The parts of a flattened type stand where it is used, so nothing names it.
    types.remove("Reply");
    let value = json!({
        "protocolVersion":protocol::VERSION,
        "ffiAbiVersion":22,
        "types":types,
        "everyCommand":envelope(&command, &commands, &names),
        "commands":shown(&commands, &names),
        "everyEvent":envelope(&event, &events, &names),
        "events":shown(&events, &names),
        "chat":{"pipe":pipe::CHAT_PIPE,"frames":shown(&frames, &names),"requests":shown(&requests, &names)},
        "video":video(),
        "terminal":{"rawInputMaxBytes":terminal::TERMINAL_INPUT_MAX_BYTES},
    });
    let mut out = String::new();
    write(&value, 0, &mut out);
    Ok(out + "\n")
}

fn video() -> Value {
    use kodosi_runtime::video::Codec;
    json!({
        "codecs":{"h264":Codec::H264.wire(),"hevc":Codec::Hevc.wire()},
        "kinds":{"delta":0,"key":1,"anchor":2},
        "detail":"on_video_detail receives a borrowed binary Selkies still update (8). A reset or clear applies to the immediately following video frame. A partially superseded tile has local kind 3: after the tile rectangle, a big-endian u16 count and that many tile-relative (x,y,width,height) u16 rectangles restrict the following PNG to unchanged pixels. The runtime returns tile receipts separately. The app acknowledges video only.",
        "results":{"taken":0,"failed":1},
        "calls":"after kodosi_video_watch the runtime calls on_video_message, on_video_detail, on_video_sound and on_video_frame of the pipe in pipe order, on a thread of that pipe and never two at once, and on_video_frame only with frames that the decoder can take; the app waits for a slow decoder up to about a second and returns failed only when the decoder cannot go on",
        "acknowledgements":"the runtime acknowledges each frame of the pipe in arrival order: a frame that the decoder cannot take when it arrives, a frame handed to the app when on_video_frame returns; it asks for a keyframe after failed and kodosi_video_restart, and once a second while it waits and frames keep coming",
        "stale":"on_video_stale says true when the picture is not the stream's newest any more, because a repair took longer than a moment or the stream went silent, so the app rests it; false when it is the newest again without a frame; the next on_video_frame ends a rest too",
        "connection":"a desktop app watches each pipe on its own local connection whose hello names the pipe: the host sends 0 and JSON, 1 and a frame, 3 and browser audio, 8 and an original-color tile, or 2 with the flag of on_video_stale (1 or 0); the app answers each video frame with 3 (taken) or 4 (failed) and sends 5 when its decoder starts over",
    })
}

fn contract_file() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../protocol/desktop-runtime.json")
}

fn main() -> Result<()> {
    fs::write(contract_file(), rendered()?)?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const ID: &str = "11111111-1111-4111-8111-111111111111";
    #[cfg(unix)]
    const DIRECTORY: &str = "/tmp/project";
    #[cfg(windows)]
    const DIRECTORY: &str = r"C:\project";
    #[cfg(unix)]
    const WORKTREES: &str = "/tmp/branches";
    #[cfg(windows)]
    const WORKTREES: &str = r"C:\branches";

    fn matches(schema: &Value, value: &Value) -> bool {
        if let Some(variants) = schema.get("oneOf").and_then(Value::as_array) {
            return variants
                .iter()
                .filter(|schema| matches(schema, value))
                .count()
                == 1;
        }
        if let Some(variants) = schema.get("anyOf").and_then(Value::as_array) {
            return variants.iter().any(|schema| matches(schema, value));
        }
        if let Some(expected) = schema.get("const") {
            return value == expected;
        }
        match schema["type"].as_str() {
            Some("object") => {
                let Some(object) = value.as_object() else {
                    return false;
                };
                let properties = schema["properties"].as_object().unwrap();
                schema["required"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|key| object.contains_key(key.as_str().unwrap()))
                    && object.iter().all(|(key, value)| {
                        properties
                            .get(key)
                            .is_some_and(|schema| matches(schema, value))
                    })
            }
            Some("array") => value
                .as_array()
                .is_some_and(|values| values.iter().all(|value| matches(&schema["items"], value))),
            Some("string") => value.is_string(),
            Some("boolean") => value.is_boolean(),
            Some("integer") => value.is_i64() || value.is_u64(),
            Some("number") => value.is_number(),
            Some("null") => value.is_null(),
            _ => false,
        }
    }

    fn sample(schema: &Value) -> Value {
        if let Some(variants) = schema
            .get("oneOf")
            .or_else(|| schema.get("anyOf"))
            .and_then(Value::as_array)
        {
            return sample(&variants[0]);
        }
        if let Some(value) = schema.get("const") {
            return value.clone();
        }
        match schema["type"].as_str().unwrap() {
            "object" => Value::Object(
                schema["properties"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(key, value)| (key.clone(), sample(value)))
                    .collect(),
            ),
            "array" => json!([sample(&schema["items"])]),
            "string" => json!(ID),
            "boolean" => json!(true),
            "integer" | "number" => json!(1),
            "null" => Value::Null,
            other => panic!("unsupported test shape {other}"),
        }
    }

    fn leaves(schema: &Value) -> Vec<&Value> {
        schema.get("oneOf").and_then(Value::as_array).map_or_else(
            || vec![schema],
            |variants| variants.iter().flat_map(leaves).collect(),
        )
    }

    #[test]
    fn the_contract_file_is_what_the_rust_definitions_give() {
        assert!(
            fs::read_to_string(contract_file()).unwrap() == rendered().unwrap(),
            "protocol/desktop-runtime.json is stale. Run: cargo run --manifest-path runtime/Cargo.toml --locked --bin protocol-gen"
        );
    }

    #[test]
    fn every_event_schema_decodes_and_round_trips_through_serde() {
        let schema = schema::<protocol::Event>(Direction::Output, &Names::default()).unwrap();
        let variants = leaves(&schema);
        for variant in variants {
            let mut value = sample(variant);
            // The contract calls this a string, but the engine knows each of its words.
            if let Some(result) = value.pointer_mut("/answer/state/result") {
                *result = json!("stopped");
            }
            let event: protocol::Event = serde_json::from_value(value.clone())
                .unwrap_or_else(|error| panic!("{value}: {error}"));
            let mut encoded = serde_json::to_value(&event).unwrap();
            kodosi_runtime::text::render(&mut encoded, kodosi_runtime::text::Language::English);
            assert!(
                matches(&schema, &encoded),
                "event {} did not match generated schema",
                event.event.kind()
            );
            assert_eq!(encoded["type"], value["type"]);
            assert_eq!(encoded["type"], event.event.kind());
            assert_eq!(value["requestId"].as_str(), event.event.request_id());
        }
    }

    /// A conversation's key is a hash, wherever a command carries one.
    fn key_conversations(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields {
                    if name == "conversation" && field.is_string() {
                        *field = json!("ab".repeat(32));
                    } else {
                        key_conversations(field);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(key_conversations),
            _ => {}
        }
    }

    #[test]
    fn every_command_generated_input_shape_decodes_and_round_trips() {
        let schema =
            schema::<protocol::CommandEnvelope>(Direction::Input, &Names::default()).unwrap();
        for variant in leaves(&schema) {
            let mut value = sample(variant);
            let object = value.as_object_mut().unwrap();
            for (name, replacement) in [
                ("name", json!("Terminal")),
                ("username", json!("example")),
                (
                    "invite",
                    json!(format!("kodosi:example:{}", "ab".repeat(32))),
                ),
                ("workingDir", json!(DIRECTORY)),
                ("workingDirectory", json!(DIRECTORY)),
                ("path", json!(DIRECTORY)),
                ("paths", json!([DIRECTORY])),
                ("pictures", json!([DIRECTORY])),
                ("files", json!([DIRECTORY])),
                ("promptFor", Value::Null),
                ("folder", json!(DIRECTORY)),
                ("address", json!("https://example.com")),
                ("worktrees", json!(WORKTREES)),
                ("branch", json!("fix/login")),
                ("rows", json!(24)),
                ("cols", json!(80)),
                ("widthPixels", json!(800)),
                ("heightPixels", json!(480)),
                ("cellWidthPixels", json!(10)),
                ("cellHeightPixels", json!(20)),
                ("hardware", json!("02:11:22:33:44:55")),
                (
                    "sleeper",
                    json!({"system":"linux","links":[{"hardware":"02:11:22:33:44:55",
                        "medium":"cable","address":"192.0.2.10","prefix":24,"wakes":"on"}]}),
                ),
            ] {
                if let Some(field) = object.get_mut(name) {
                    *field = replacement;
                }
            }
            if object["type"] == "push.register" {
                object["token"] = json!("ab".repeat(32));
            }
            if object["type"] == "chat.picture" {
                object["name"] = json!("picture-0123456789abcdef.png");
            }
            key_conversations(&mut value);
            for without in left_out(value["type"].as_str().unwrap()) {
                let mut value = value.clone();
                for name in *without {
                    value[name] = Value::Null;
                }
                let command: protocol::CommandEnvelope = serde_json::from_value(value.clone())
                    .unwrap_or_else(|error| panic!("{value}: {error}"));
                assert_eq!(value["type"], command.command.operation());
                assert_eq!(value["requestId"], command.command.request_id());
                assert!(matches(&schema, &serde_json::to_value(command).unwrap()));
            }
        }
    }

    /// What a command has to leave out, once for each way to give it.
    fn left_out(command: &str) -> &'static [&'static [&'static str]] {
        match command {
            // A session starts with a command, an agent, a conversation, or like another one.
            "session.create" => &[
                &["agent", "resume", "like"],
                &["command", "resume", "like"],
                &["command", "agent", "like", "prompt", "branch"],
                &["command", "agent", "resume", "prompt"],
            ],
            _ => &[&[]],
        }
    }
}
