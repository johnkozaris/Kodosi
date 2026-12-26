//! A form that a tool asks a person to fill in, as questions with answers.

use std::ops::RangeInclusive;

use serde_json::{Map, Value, json};

use super::bodies::own_words;
use crate::{
    chat::{
        host::{
            MOST_OPTIONS, MOST_QUESTIONS, MOST_TARGET,
            asks::{Fields, Filled},
            cut::start_of,
            json::text,
        },
        questions::{ChatAnswer, ChatOption, ChatPick, ChatQuestion},
    },
    text::Text,
};

pub(super) struct Form(Vec<Field>);

struct Field {
    name: String,
    optional: bool,
    other: Option<String>,
    kind: Kind,
}

enum Kind {
    Text(RangeInclusive<usize>),
    Number {
        integer: bool,
        range: RangeInclusive<f64>,
    },
    Choice {
        multiple: bool,
        count: RangeInclusive<usize>,
        options: Vec<(Text, Value)>,
    },
}

impl Form {
    pub(super) fn copilot(request: &Value) -> Option<(Vec<ChatQuestion>, Self)> {
        Self::read(request, false)
    }

    pub(super) fn antigravity(request: &Value) -> Option<(Vec<ChatQuestion>, Self)> {
        Self::read(request, true)
    }

    fn read(request: &Value, numbered: bool) -> Option<(Vec<ChatQuestion>, Self)> {
        if request.get("mode").is_some_and(|mode| mode != "form") || request.get("url").is_some() {
            return None;
        }
        let schema = request.get("requestedSchema")?;
        let properties = schema.get("properties")?.as_object()?;
        let keys = names_of(properties, numbered)?;
        let required = required_of(schema, &keys)?;
        let mut fields = Vec::new();
        let mut questions = Vec::new();
        let message = text(request, "message").trim();
        for &name in &keys {
            let optional = !required.contains(&name.as_str());
            let schema = &properties[name];
            let kind = Kind::read(schema)?;
            let (options, multiple) = kind.choices();
            let other = numbered
                .then(|| format!("{name}_other"))
                .filter(|key| properties.contains_key(key));
            if let Some(key) = &other
                && (options.is_empty() || properties[key]["type"] != "string")
            {
                return None;
            }
            let title = text(schema, "title").trim();
            let about = text(schema, "description").trim();
            let question = if !numbered && keys.len() == 1 && !message.is_empty() {
                message
            } else if numbered && !title.is_empty() {
                title
            } else {
                [about, title, message, name]
                    .into_iter()
                    .find(|s| !s.is_empty())?
            };
            let header = if keys.len() > 1 && questions.is_empty() && message != question {
                message
            } else if title != question {
                title
            } else {
                ""
            };
            questions.push(ChatQuestion {
                header: start_of(header, MOST_TARGET).to_owned(),
                question: start_of(question, MOST_TARGET * 2).to_owned(),
                options,
                multiple,
                // Who asks one thing waits for it, also when the schema of the form does not say so.
                optional: optional && keys.len() > 1,
            });
            fields.push(Field {
                name: name.clone(),
                optional,
                kind,
                other,
            });
        }
        Some((questions, Self(fields)))
    }
}

/// The names of the fields in their order. A `numbered` form has the free words for a choice in a
/// field of their own beside it, which is no question.
fn names_of(properties: &Map<String, Value>, numbered: bool) -> Option<Vec<&String>> {
    if properties.len() > MOST_QUESTIONS * 2 {
        return None;
    }
    let mut names = properties.keys().collect::<Vec<_>>();
    if numbered {
        names.retain(|name| {
            name.strip_suffix("_other")
                .is_none_or(|base| !properties.contains_key(base))
        });
        names.sort_by_key(|name| {
            name.trim_start_matches(|c: char| !c.is_ascii_digit())
                .parse::<u64>()
                .unwrap_or(u64::MAX)
        });
    }
    (1..=MOST_QUESTIONS).contains(&names.len()).then_some(names)
}

/// The fields that need an answer. `None` when the form names one twice, or one that it does not have.
fn required_of<'a>(schema: &'a Value, names: &[&String]) -> Option<Vec<&'a str>> {
    let mut required = Vec::new();
    let Some(listed) = schema.get("required") else {
        return Some(required);
    };
    for name in listed.as_array()? {
        let name = name.as_str()?;
        if !names.iter().any(|known| *known == name) || required.contains(&name) {
            return None;
        }
        required.push(name);
    }
    Some(required)
}

impl Fields for Form {
    /// Words instead of an answer count when there is one field that takes them.
    fn fill(&self, answer: &ChatAnswer) -> Filled {
        let mut content = Map::new();
        let fits = match (answer, self.0.as_slice()) {
            (ChatAnswer::Answers { answers }, fields) if answers.len() == fields.len() => {
                let mut fields = fields.iter().zip(answers);
                fields.all(|(field, given)| field.answer(given, &mut content).is_some())
            }
            (ChatAnswer::Deny { text: Some(words) }, [field]) if field.takes_text(words) => {
                let words = ChatPick::Words(words.clone());
                field.answer(&[words], &mut content).is_some()
            }
            (ChatAnswer::Deny { .. }, _) => return Filled::Not,
            _ => false,
        };
        if fits {
            Filled::Hears(json!({"action": "accept", "content": content}))
        } else {
            Filled::Wrong
        }
    }

    fn shown(&self, hears: &Value) -> Vec<Text> {
        let content = &hears["content"];
        self.0.iter().map(|field| field.shown(content)).collect()
    }
}

impl Kind {
    /// What a person can choose from, and whether more than one.
    fn choices(&self) -> (Vec<ChatOption>, bool) {
        let Self::Choice {
            options, multiple, ..
        } = self
        else {
            return (Vec::new(), false);
        };
        let options = options.iter().map(|(label, _)| ChatOption {
            label: label.clone(),
            description: String::new(),
        });
        (options.collect(), *multiple)
    }

    fn read(schema: &Value) -> Option<Self> {
        let multiple = text(schema, "type") == "array";
        let shape = if multiple {
            schema.get("items")?
        } else {
            schema
        };
        let choices = shape
            .get("enum")
            .or_else(|| shape.get("oneOf"))
            .or_else(|| shape.get("anyOf"));
        if let Some(choices) = choices {
            let choices = choices.as_array()?;
            if choices.is_empty() || choices.len() > MOST_OPTIONS {
                return None;
            }
            let mut options = Vec::with_capacity(choices.len());
            for (index, choice) in choices.iter().enumerate() {
                let value = choice.get("const").unwrap_or(choice);
                let label = choice["title"]
                    .as_str()
                    .or_else(|| shape["enumNames"].get(index)?.as_str())
                    .or_else(|| value.as_str())?
                    .trim();
                if label.is_empty()
                    || label.len() > MOST_TARGET
                    || !(value.is_string() || value.is_number() || value.is_boolean())
                    || options
                        .iter()
                        .any(|(name, id)| *name == Text::verbatim(label) || id == value)
                {
                    return None;
                }
                options.push((Text::verbatim(label), value.clone()));
            }
            let count = if multiple {
                let count = size_range(schema, "minItems", "maxItems");
                if count.is_empty() || *count.start() > options.len() || *count.end() == 0 {
                    return None;
                }
                count
            } else {
                1..=1
            };
            return Some(Self::Choice {
                multiple,
                count,
                options,
            });
        }
        match text(schema, "type") {
            "string" => {
                let length = size_range(schema, "minLength", "maxLength");
                (!length.is_empty() && *length.end() > 0).then_some(Self::Text(length))
            }
            kind @ ("integer" | "number") => {
                let lower = schema["minimum"].as_f64().unwrap_or(f64::NEG_INFINITY);
                let upper = schema["maximum"].as_f64().unwrap_or(f64::INFINITY);
                (lower <= upper).then_some(Self::Number {
                    integer: kind == "integer",
                    range: lower..=upper,
                })
            }
            "boolean" => Some(Self::Choice {
                multiple: false,
                count: 1..=1,
                options: vec![
                    (text!("Yes"), Value::Bool(true)),
                    (text!("No"), Value::Bool(false)),
                ],
            }),
            _ => None,
        }
    }
}

fn is_called(label: &Text, words: &str) -> bool {
    label.to_string() == words.trim()
}

fn size_range(schema: &Value, minimum: &str, maximum: &str) -> RangeInclusive<usize> {
    let size = |key: &str| usize::try_from(schema[key].as_u64()?).ok();
    size(minimum).unwrap_or(0)..=size(maximum).unwrap_or(usize::MAX)
}

impl Field {
    fn takes_text(&self, words: &str) -> bool {
        match &self.kind {
            Kind::Choice { options, .. } => {
                (self.optional && self.other.is_some())
                    || options.iter().any(|(label, _)| is_called(label, words))
            }
            Kind::Text(_) | Kind::Number { .. } => true,
        }
    }

    fn answer(&self, given: &[ChatPick], content: &mut Map<String, Value>) -> Option<()> {
        if self.optional && given.iter().all(ChatPick::is_blank) {
            return Some(());
        }
        let words = match given {
            [ChatPick::Words(words)] => words.trim(),
            _ => "",
        };
        let value = match &self.kind {
            Kind::Text(length) => {
                if words.is_empty() || !length.contains(&words.chars().count()) {
                    return None;
                }
                Value::String(words.to_owned())
            }
            Kind::Number { integer, range } => {
                let value = if *integer {
                    serde_json::Number::from(words.parse::<i64>().ok()?)
                } else {
                    serde_json::Number::from_f64(words.parse().ok()?)?
                };
                if !range.contains(&value.as_f64()?) {
                    return None;
                }
                Value::Number(value)
            }
            Kind::Choice {
                multiple,
                count,
                options,
            } => {
                let mut values = Vec::new();
                if !count.contains(&given.len()) || given.len() > options.len() {
                    return None;
                }
                for pick in given {
                    let option = match pick {
                        ChatPick::Option(place) => options.get(usize::try_from(*place).ok()?),
                        ChatPick::Words(words) => {
                            options.iter().find(|(label, _)| is_called(label, words))
                        }
                    };
                    let Some((_, value)) = option else {
                        if words.is_empty() || !self.optional {
                            return None;
                        }
                        content.insert(self.other.clone()?, Value::String(words.to_owned()));
                        return Some(());
                    };
                    if values.contains(value) {
                        return None;
                    }
                    values.push(value.clone());
                }
                if *multiple {
                    Value::Array(values)
                } else {
                    values.pop()?
                }
            }
        };
        content.insert(self.name.clone(), value);
        Some(())
    }

    fn shown(&self, content: &Value) -> Text {
        let mut labels = Vec::new();
        let given = &content[&self.name];
        for value in given
            .as_array()
            .map_or(std::slice::from_ref(given), Vec::as_slice)
        {
            if let Kind::Choice { options, .. } = &self.kind
                && let Some((label, _)) = options.iter().find(|(_, id)| id == value)
            {
                labels.push(label.clone());
            } else if let Some(words) = value.as_str() {
                labels.push(own_words(words));
            } else if value.is_number() {
                labels.push(Text::verbatim(value.to_string()));
            }
        }
        if let Some(words) = self.other.as_ref().and_then(|key| content[key].as_str()) {
            labels.push(own_words(words));
        }
        // Only a yes or a no is ours, and that stands alone.
        if let [label] = labels.as_slice() {
            return label.clone();
        }
        let labels = labels.iter().map(Text::to_string).collect::<Vec<_>>();
        Text::verbatim(labels.join(", "))
    }
}
