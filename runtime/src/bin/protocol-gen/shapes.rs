//! What a type of the engine looks like as JSON, from its fields and their serde attributes.

use std::{cell::RefCell, collections::BTreeMap};

use kodosi_runtime::{Error, Result};
use serde_json::{Map, Value, json};
use specta::{
    Type, Types,
    datatype::{Attributes, DataType, Fields, NamedReferenceType, Primitive, Reference},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Direction {
    Input,
    Output,
}

/// The named types by what they look like on the wire. Types that look the same have no name here.
pub(super) type Names = RefCell<BTreeMap<String, (Option<String>, Value)>>;

struct Shapes<'a> {
    types: Types,
    direction: Direction,
    names: &'a Names,
}

pub(super) fn schema<T: Type>(direction: Direction, names: &Names) -> Result<Value> {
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
