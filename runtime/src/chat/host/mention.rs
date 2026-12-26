//! The agents, files and pictures that a person names in a message.

use std::sync::Arc;

use super::{
    command::is_command,
    cut::{ends_of, joined},
    relay,
};
use crate::{
    agents::Agent,
    chat::{
        MOST_MESSAGE,
        facts::ChatPeer,
        from_note::FromNote,
        items::{ChatBody, ChatFile, ChatMention, ChatPerson, ChatPicture, ChatRelay},
    },
    files::MOST_MESSAGE_FILES,
};

const NAMED: &str = "[Kodosi] @";
const DETAILS: &str = " in a Kodosi session. Details: kodosi session info \"";
const HANDED: &str = "[Kodosi] Hand-off: continue the work of @";
const READ_IT: &str = " in a Kodosi session. Read its conversation: kodosi session read \"";
const READ_END: &str = "\" --conversation";
const PICTURE: &str = "[Kodosi] The person sent a picture. Read this file to see it: ";
/// Claude attaches a picture that a message names like this, and then it does not ask to read it.
const ATTACHED: &str = "[Kodosi] The person sent a picture: @\"";
const ATTACHED_END: &str = "\"";
const FILE: &str = "[Kodosi] The person sent a file: ";

pub(crate) type Peers = Arc<Vec<Peer>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Peer {
    pub(crate) shown: ChatPeer,
    pub(crate) name: String,
    pub(crate) agent: Agent,
}

impl Peer {
    pub(crate) fn new(shown: ChatPeer, agent: Agent) -> Self {
        Self {
            name: relay::name(&shown.name),
            shown,
            agent,
        }
    }

    fn mention(&self) -> ChatMention {
        ChatMention {
            name: self.name.clone(),
            agent: self.agent.name().to_owned(),
        }
    }
}

/// A message as a person sees it, and as an agent reads it.
#[derive(Default)]
pub(super) struct Message {
    pub(super) words: String,
    pub(super) from_note: Option<FromNote>,
    pub(super) relay: Option<ChatRelay>,
    pub(super) mentions: Vec<ChatMention>,
    pub(super) handoff: Option<ChatMention>,
    pub(super) pictures: Vec<ChatPicture>,
    pub(super) files: Vec<ChatFile>,
    pub(super) said: String,
}

impl From<String> for Message {
    fn from(said: String) -> Self {
        let (words, from_note) = FromNote::apart(&said);
        Self {
            words: words.to_owned(),
            from_note,
            said,
            ..Self::default()
        }
    }
}

impl Message {
    pub(super) fn naming(words: String, peers: &[Peer]) -> Self {
        let named = named(&words, peers);
        if named.is_empty() || is_command(&words) {
            return words.into();
        }
        let lines = named
            .iter()
            .map(|peer| {
                format!(
                    "{NAMED}{name} is {agent}{DETAILS}{name}\"",
                    name = peer.name,
                    agent = peer.agent.label()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        Self {
            said: format!("{words}\n\n{lines}"),
            mentions: named.iter().map(|peer| peer.mention()).collect(),
            ..words.into()
        }
    }

    pub(super) fn with_files(self, paths: &[String]) -> Self {
        Self {
            said: with_lines(&self.said, FILE, paths, ""),
            files: paths.iter().map(|path| file(path)).collect(),
            ..self
        }
    }

    pub(super) fn handing(peer: &Peer) -> Self {
        Self {
            handoff: Some(peer.mention()),
            said: format!(
                "{HANDED}{name}, {agent}{READ_IT}{name}{READ_END}",
                name = peer.name,
                agent = peer.agent.label()
            ),
            ..Self::default()
        }
    }

    /// Reads it back from what an agent got.
    pub(super) fn heard(said: &str, parse_relay: bool) -> Self {
        let mut heard = Self::default();
        let mut words = said.trim_end();
        loop {
            let (before, line) = words.rsplit_once('\n').unwrap_or(("", words));
            let path = |start: &str| line.strip_prefix(start).filter(|path| !path.is_empty());
            let attached = line.strip_circumfix(ATTACHED, ATTACHED_END);
            if let Some(mention) = mention_in(line) {
                heard.mentions.push(mention);
            } else if heard.handoff.is_none()
                && let Some(handoff) = handoff_in(line)
            {
                heard.handoff = Some(handoff);
            } else if let Some(path) = path(PICTURE).or(attached) {
                heard.pictures.push(picture(path));
            } else if let Some(path) = path(FILE) {
                heard.files.push(file(path));
            } else {
                break;
            }
            words = before.trim_end();
        }
        heard.mentions.reverse();
        heard.pictures.reverse();
        heard.files.reverse();
        if let Some((words, relay)) = parse_relay.then(|| relay::parse(words)).flatten() {
            (heard.words, heard.relay) = (words, Some(relay));
        } else {
            let (words, from_note) = FromNote::apart(words);
            (heard.words, heard.from_note) = (words.to_owned(), from_note);
        }
        heard
    }
}

/// What a person said, as the chat shows it.
pub(super) fn person(said: &str, by: Option<ChatPerson>) -> ChatBody {
    pictured(said, by, Vec::new())
}

pub(super) fn pictured(said: &str, by: Option<ChatPerson>, pictures: Vec<ChatPicture>) -> ChatBody {
    let heard = Message::heard(said, by.is_none());
    ChatBody::Person {
        text: ends_of(&heard.words, MOST_MESSAGE),
        from_note: heard.from_note.map(|note| FromNote {
            text: ends_of(&note.text, MOST_MESSAGE),
            ..note
        }),
        by,
        relay: heard.relay,
        mentions: heard.mentions,
        handoff: heard.handoff,
        pictures: heard
            .pictures
            .into_iter()
            .chain(pictures)
            .take(MOST_MESSAGE_FILES)
            .collect(),
        files: heard.files.into_iter().take(MOST_MESSAGE_FILES).collect(),
    }
}

/// A message where there is only room for text: who sent it when that was not the person, the words,
/// and the names of what came with them.
pub(crate) fn in_words(said: &str) -> String {
    let all = |parts: &[&str], between| joined(parts.iter().copied(), between, usize::MAX);
    let heard = Message::heard(said, true);
    let relay = heard.relay.unwrap_or_default();
    let mut senders = [&*relay.session, &*relay.agent_label, &*relay.person].into_iter();
    let sender = senders.find(|name| !name.is_empty()).unwrap_or_default();
    let from = all(&[sender, &relay.project], " · ");
    let first = all(&[&from, &heard.words], ": ");
    let handoff = heard.handoff.map(|peer| format!("@{}", peer.name));
    let mut lines = vec![&*first];
    lines.extend(heard.from_note.as_ref().map(|note| &*note.name));
    lines.extend(handoff.as_deref());
    lines.extend(heard.pictures.iter().map(|picture| &*picture.name));
    lines.extend(heard.files.iter().map(|file| &*file.name));
    all(&lines, "\n")
}

pub(super) fn with_pictures(said: &str, pictures: &[String]) -> String {
    with_lines(said, PICTURE, pictures, "")
}

pub(super) fn with_attached_pictures(said: &str, pictures: &[String]) -> String {
    with_lines(said, ATTACHED, pictures, ATTACHED_END)
}

fn with_lines(said: &str, start: &str, paths: &[String], end: &str) -> String {
    if paths.is_empty() {
        return said.to_owned();
    }
    let lines = paths
        .iter()
        .map(|path| format!("{start}{path}{end}"))
        .collect::<Vec<_>>()
        .join("\n");
    if said.is_empty() {
        lines
    } else {
        format!("{said}\n\n{lines}")
    }
}

pub(super) fn picture(path: &str) -> ChatPicture {
    ChatPicture {
        name: crate::paths::name(path).to_owned(),
        ..ChatPicture::default()
    }
}

pub(super) fn file(path: &str) -> ChatFile {
    ChatFile {
        name: crate::paths::name(path).to_owned(),
    }
}

fn named<'peers>(words: &str, peers: &'peers [Peer]) -> Vec<&'peers Peer> {
    if !words.contains('@') {
        return Vec::new();
    }
    let names = crate::names::MentionNames::new(peers.iter().map(|peer| peer.shown.name.as_str()));
    let mut found = Vec::<&Peer>::new();
    for (_, index) in names.find(words) {
        let peer = &peers[index];
        if !found.iter().any(|known| std::ptr::eq(*known, peer)) {
            found.push(peer);
        }
    }
    found
}

fn mention_in(line: &str) -> Option<ChatMention> {
    let (head, name) = line.strip_circumfix(NAMED, '"')?.rsplit_once(DETAILS)?;
    let label = head.strip_prefix(name)?.strip_prefix(" is ")?;
    Some(ChatMention {
        name: name.to_owned(),
        agent: labeled(label),
    })
}

fn handoff_in(line: &str) -> Option<ChatMention> {
    let (head, name) = line
        .strip_circumfix(HANDED, READ_END)?
        .rsplit_once(READ_IT)?;
    let label = head.strip_prefix(name)?.strip_prefix(", ")?;
    Some(ChatMention {
        name: name.to_owned(),
        agent: labeled(label),
    })
}

pub(super) fn labeled(label: &str) -> String {
    Agent::ALL
        .into_iter()
        .find(|agent| agent.label() == label)
        .map_or_else(String::new, |agent| agent.name().to_owned())
}
