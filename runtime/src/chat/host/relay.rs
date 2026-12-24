//! A message from another agent, a project or a person, as the agent reads it and as the chat shows
//! it.

use uuid::Uuid;

use super::{MOST_TARGET, cut::start_of, mention::labeled};
use crate::chat::items::ChatRelay;

const MOST_TEXT: usize = 500;
const MOST_NAME: usize = 80;
const MOST_FOLDER: usize = 200;

const PREFIX: &str = "[Kodosi] ";
const FROM: &str = "Message from ";
const SAID: &str = ": \"";
const AGENT_OF: &str = " (agent of ";
const SESSION_ID: &str = ", id ";
const SESSION: &str = ", session \"";
const PROJECT: &str = " in the project \"";
const BATCH: &str = " messages in the project \"";
const AUTHORS: &str = "\" name your session, from ";
const READ: &str = ". Read them with kodosi project read --since ";
const POST: &str = " If you answer: kodosi project post \"text\" --project ";
const REPLY: &str = " If you answer: kodosi session message \"";
const REPLY_END: &str = "\" \"text\".";
const JUDGMENT: &str =
    " Use your own judgment and your current work to decide if and how to act on ";
pub(crate) const LOCAL_PERSON: &str = "the person";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Sender {
    Person(String),
    Agent {
        person: String,
        agent: String,
        terminal: Option<Place>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub id: Uuid,
    pub name: String,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mention {
    pub author: String,
    pub project: String,
    pub project_id: Uuid,
    pub from: Sender,
    pub text: String,
    pub position: u64,
}

pub(crate) fn mention_line(mentions: &[Mention]) -> Option<String> {
    let first = mentions.first()?;
    let project = name(&first.project);
    let id = first.project_id;
    let post = format!("{POST}{id}.");
    if let [mention] = mentions {
        return Some(format!(
            "{PREFIX}{FROM}{}{PROJECT}{project}\": \"{}\"{post}{JUDGMENT}it.",
            describe(&mention.from, true),
            plain(&mention.text, MOST_TEXT)
        ));
    }
    let first = mentions.iter().map(|mention| mention.position).min()?;
    let mut authors = Vec::new();
    for mention in mentions {
        let author = describe(&mention.from, false);
        if !authors.contains(&author) {
            authors.push(author);
        }
    }
    Some(format!(
        "{PREFIX}{}{BATCH}{project}{AUTHORS}{}{READ}{} --project {id}.{post}{JUDGMENT}them.",
        mentions.len(),
        listed(&authors),
        first.saturating_sub(1)
    ))
}

pub(crate) fn message_line(from: &Sender, text: &str) -> String {
    let answer = match from {
        Sender::Agent {
            terminal: Some(place),
            ..
        } => format!("{REPLY}{}{REPLY_END}", place.id),
        _ => String::new(),
    };
    format!(
        "{PREFIX}{FROM}{}: \"{}\"{answer}{JUDGMENT}it.",
        describe(from, true),
        plain(text, crate::protocol::MESSAGE_MAX_BYTES)
    )
}

pub(super) fn name(text: &str) -> String {
    plain(text, MOST_NAME)
}

fn describe(from: &Sender, with_place: bool) -> String {
    match from {
        Sender::Person(person) => name(person),
        Sender::Agent {
            person,
            agent,
            terminal,
        } => {
            let mut who = format!("{}{AGENT_OF}{}", name(agent), name(person));
            if with_place && let Some(place) = terminal {
                who.push_str(&format!(
                    "{SESSION_ID}{}{SESSION}{}\"",
                    place.id,
                    name(&place.name)
                ));
                if let Some(folder) = &place.folder {
                    who.push_str(", folder ");
                    who.push_str(&plain(folder, MOST_FOLDER));
                }
            }
            who.push(')');
            who
        }
    }
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn plain(text: &str, most: usize) -> String {
    let words = text
        .split(|character: char| character.is_whitespace() || character.is_control())
        .filter_map(|word| crate::terminal::display_text(word, word.len()))
        .collect::<Vec<_>>()
        .join(" ");
    if words.chars().count() <= most {
        return words;
    }
    let mut clipped = words.chars().take(most).collect::<String>();
    clipped.push('…');
    clipped
}

/// Reads such a line back: what it says, and who said it.
pub(super) fn parse(text: &str) -> Option<(String, ChatRelay)> {
    let rest = text.trim().strip_prefix(PREFIX)?;
    let Some(rest) = rest.strip_prefix(FROM) else {
        return several(rest);
    };
    let rest = rest.strip_suffix("it.")?.strip_suffix(JUDGMENT)?;
    let (rest, in_project, reply) = if let Some(rest) = without_post(rest) {
        (rest, true, None)
    } else if let Some(rest) = rest.strip_suffix(REPLY_END) {
        let (rest, session) = rest.rsplit_once(REPLY)?;
        (rest, false, Some(session))
    } else {
        (rest, false, None)
    };
    let (mut relay, rest) = sender(rest.strip_suffix('"')?)?;
    if reply.is_some() && reply != relay.session_id.as_deref() {
        return None;
    }
    let words = if in_project {
        let (project, words) = rest.strip_prefix(PROJECT)?.split_once("\": \"")?;
        relay.project = start_of(project, MOST_TARGET).to_owned();
        words
    } else {
        rest.strip_prefix(SAID)?
    };
    Some((words.to_owned(), relay))
}

fn without_post(rest: &str) -> Option<&str> {
    let (rest, project) = rest.strip_suffix('.')?.rsplit_once(POST)?;
    Uuid::parse_str(project).ok().map(|_| rest)
}

fn several(rest: &str) -> Option<(String, ChatRelay)> {
    let rest = without_post(rest.strip_suffix("them.")?.strip_suffix(JUDGMENT)?)?;
    let (count, rest) = rest.split_once(BATCH)?;
    let (project, rest) = rest.split_once(AUTHORS)?;
    let (authors, _) = rest.rsplit_once(READ)?;
    let relay = ChatRelay {
        person: start_of(authors, MOST_TARGET).to_owned(),
        project: start_of(project, MOST_TARGET).to_owned(),
        count: count.parse().ok().filter(|count| *count > 1)?,
        ..ChatRelay::default()
    };
    Some((String::new(), relay))
}

/// Who wrote the message, and what follows. The words come last, so nothing in them counts.
fn sender(text: &str) -> Option<(ChatRelay, &str)> {
    let ends = |at: usize, text: &str| {
        let rest = &text[at..];
        rest.starts_with(PROJECT) || rest.starts_with(SAID)
    };
    let agent = text.split_once(AGENT_OF);
    let Some((label, rest)) = agent.filter(|(label, _)| !label.contains(SAID)) else {
        let (at, _) = text.char_indices().find(|(at, _)| ends(*at, text))?;
        let (person, rest) = text.split_at(at);
        let relay = ChatRelay {
            person: start_of(person, MOST_TARGET).to_owned(),
            ..ChatRelay::default()
        };
        return (!person.is_empty()).then_some((relay, rest));
    };
    let mut brackets = rest.match_indices(')');
    let (at, _) = brackets.find(|(at, _)| ends(at + 1, rest))?;
    let (details, rest) = (&rest[..at], &rest[at + 1..]);
    let (person, place) = details.split_once(SESSION_ID).unwrap_or((details, ""));
    let (id, place) = place.split_once(SESSION).unwrap_or_default();
    let session = match place.split_once("\", folder ") {
        Some((session, _)) => session,
        None => place.strip_suffix('"').unwrap_or(place),
    };
    let person = Some(person).filter(|person| *person != LOCAL_PERSON);
    let relay = ChatRelay {
        person: start_of(person.unwrap_or_default(), MOST_TARGET).to_owned(),
        agent: labeled(label),
        agent_label: start_of(label, MOST_TARGET).to_owned(),
        session: start_of(session, MOST_TARGET).to_owned(),
        session_id: Uuid::parse_str(id).ok().map(|_| id.to_owned()),
        ..ChatRelay::default()
    };
    Some((relay, rest))
}
