use uuid::Uuid;

use super::{ChatRelay, MOST_TARGET, mention::labeled, state::start_of};

const MOST_TEXT: usize = 500;
const MOST_NAME: usize = 80;
const MOST_FOLDER: usize = 200;

const PREFIX: &str = "[Kodosi] ";
const FROM: &str = "Message from ";
const AGENT_OF: &str = " (agent of ";
const SESSION_ID: &str = ", id ";
const SESSION: &str = ", session \"";
const PROJECT: &str = " in the project \"";
const BATCH: &str = " messages in the project \"";
const AUTHORS: &str = "\" name your session, from ";
const READ: &str = ". Read them with kodosi project read --since ";
const POST: &str = " If you answer: kodosi project post \"text\".";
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
    let post = format!("{} --project {id}.", POST.trim_end_matches('.'));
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

pub(super) fn parse(text: &str) -> Option<(String, ChatRelay)> {
    let rest = text.trim().strip_prefix(PREFIX)?;
    if let Some(single) = rest.strip_prefix(FROM) {
        single_relay(single.strip_suffix("it.")?.strip_suffix(JUDGMENT)?)
    } else {
        batch_relay(rest.strip_suffix("them.")?.strip_suffix(JUDGMENT)?)
    }
}

fn project_reply(rest: &str) -> Option<(&str, Option<&str>)> {
    if let Some(core) = rest.strip_suffix(POST) {
        return Some((core, None));
    }
    let (core, id) = rest.strip_suffix('.')?.rsplit_once(" --project ")?;
    Uuid::parse_str(id).ok()?;
    Some((core.strip_suffix(POST.trim_end_matches('.'))?, Some(id)))
}

fn single_relay(rest: &str) -> Option<(String, ChatRelay)> {
    let (core, is_project, reply_session) = if let Some((before, _)) = project_reply(rest) {
        (before, true, None)
    } else if let Some(before_end) = rest.strip_suffix(REPLY_END) {
        let (before_reply, sess) = before_end.rsplit_once(REPLY)?;
        (before_reply, false, Some(sess))
    } else {
        (rest, false, None)
    };
    let core = core.strip_suffix('"')?;
    let (from_desc, project, body) = if is_project {
        let (sender_part, after_proj_in) = split_project_header(core)?;
        let (proj, body) = after_proj_in.split_once("\": \"")?;
        (sender_part, proj, body)
    } else if let Some(sess) = reply_session {
        let (header, body) = split_agent_header(core, Some(sess))?;
        (header, "", body)
    } else if let Some((header, body)) = split_agent_header(core, None) {
        (header, "", body)
    } else {
        let (header, body) = core.split_once(": \"")?;
        (header, "", body)
    };
    let mut relay = parse_sender(from_desc, reply_session);
    if let (Some(reply), Some(id)) = (reply_session, relay.session_id.as_deref())
        && reply != id
    {
        return None;
    }
    if relay.person.is_empty() && relay.agent_label.is_empty() {
        return None;
    }
    relay.project = start_of(project, MOST_TARGET).to_owned();
    Some((body.to_owned(), relay))
}

fn split_project_header(core: &str) -> Option<(&str, &str)> {
    let (sender, rest) = core.split_once(PROJECT)?;
    // An agent label in the body must never replace the sender.
    if !sender.ends_with(')')
        && let Some(agent) = sender.find(AGENT_OF)
        && !sender[..agent].contains(": \"")
        && let Some(end) = core[agent..].find(&format!("){PROJECT}"))
    {
        let split = agent + end + 1;
        return Some((&core[..split], &core[split + PROJECT.len()..]));
    }
    Some((sender, rest))
}

fn split_agent_header<'a>(
    core: &'a str,
    reply_session: Option<&str>,
) -> Option<(&'a str, &'a str)> {
    let agent_idx = core.find(AGENT_OF)?;
    if core[..agent_idx].contains(": \"") {
        return None;
    }
    let after_start = agent_idx + AGENT_OF.len();
    let search_from = if let Some(sess) = reply_session {
        let marker = if Uuid::parse_str(sess).is_ok()
            && core[after_start..].contains(&format!("{SESSION_ID}{sess}{SESSION}"))
        {
            format!("{SESSION_ID}{sess}{SESSION}")
        } else {
            format!("{SESSION}{sess}\"")
        };
        let rel = core[after_start..].find(&marker)?;
        after_start + rel + marker.len()
    } else {
        after_start
    };
    let rel_end = core[search_from..].find("): \"")?;
    let header_end = search_from + rel_end + 1;
    Some((&core[..header_end], &core[header_end + ": \"".len()..]))
}

fn batch_relay(rest: &str) -> Option<(String, ChatRelay)> {
    let (before_reply, project_id) = project_reply(rest)?;
    let (count_str, after_count) = before_reply.split_once(BATCH)?;
    let count: u32 = count_str.parse().ok()?;
    if count < 2 {
        return None;
    }
    let (project, after_project) = after_count.split_once(AUTHORS)?;
    let (authors, since) = after_project.rsplit_once(READ)?;
    let since = since.strip_suffix('.')?;
    let since = match project_id {
        Some(id) => since.strip_suffix(id)?.strip_suffix(" --project ")?,
        None => since,
    };
    if since.is_empty() || !since.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((
        String::new(),
        ChatRelay {
            person: start_of(authors, MOST_TARGET).to_owned(),
            project: start_of(project, MOST_TARGET).to_owned(),
            count,
            ..Default::default()
        },
    ))
}

fn parse_sender(desc: &str, reply_session: Option<&str>) -> ChatRelay {
    let Some((label, details)) = desc.strip_suffix(')').and_then(|s| s.split_once(AGENT_OF)) else {
        return ChatRelay {
            person: start_of(desc, MOST_TARGET).to_owned(),
            ..Default::default()
        };
    };
    let (person, session) = if let Some(sess) = reply_session
        && let Some((who, _)) = details.split_once(&format!("{SESSION}{sess}\""))
    {
        (who, sess)
    } else if let Some((who, rest)) = details.split_once(SESSION) {
        let session = match rest.split_once("\", folder ") {
            Some((name, _)) => name,
            None => rest.strip_suffix('"').unwrap_or(rest),
        };
        (who, session)
    } else {
        (details, "")
    };
    let (person, session_id) = match person.rsplit_once(SESSION_ID) {
        Some((who, id)) if !session.is_empty() && Uuid::parse_str(id).is_ok() => {
            (who, Some(id.to_owned()))
        }
        _ => (person, None),
    };
    let person = if person == LOCAL_PERSON { "" } else { person };
    ChatRelay {
        person: start_of(person, MOST_TARGET).to_owned(),
        agent: labeled(label),
        agent_label: start_of(label, MOST_TARGET).to_owned(),
        session: start_of(session, MOST_TARGET).to_owned(),
        session_id,
        ..Default::default()
    }
}
