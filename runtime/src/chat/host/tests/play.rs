//! Plays what an agent reports into a chat, and follows it as an app does.

use super::{super::senders::Senders, *};
use crate::{
    agents::Agent,
    chat::{
        frames::{ChatChange, ChatSnapshot, ChatUpdate},
        host::state::Doing,
        items::{ChatBody, ChatItem, ChatPerson, TurnEnd},
        questions::ChatAnswer,
        steps::{ChatTool, ToolDetail},
    },
};

pub(super) const AGENTS: [&str; 4] = ["claude", "copilot", "codex", "antigravity"];

/// An agent, its chat, and a person who looks at it and writes.
pub(super) struct Play {
    pub(super) chat: Chat,
    pub(super) agent: Box<dyn agents::Adapter>,
    pub(super) view: ChatSnapshot,
    pub(super) sent: Vec<Value>,
    pub(super) open: Vec<Value>,
}

impl Play {
    pub(super) fn alone(name: &str) -> Self {
        Self::beside(name, Arc::default())
    }

    fn beside(name: &str, senders: Arc<Senders>) -> Self {
        let chat = Chat::at_home(Some("/home/sam".to_owned()), None, senders);
        Self {
            view: chat.snapshot(),
            chat,
            agent: Agent::named(name)
                .and_then(agents::adapter)
                .expect("an agent"),
            sent: Vec::new(),
            open: Vec::new(),
        }
    }

    /// The agent in its conversation "first".
    pub(super) fn new(name: &str) -> Self {
        Self::among(name, Arc::default())
    }

    /// The same on a computer that knows who wrote in its chats.
    pub(super) fn among(name: &str, senders: Arc<Senders>) -> Self {
        let mut play = Self::beside(name, senders);
        play.greets("first");
        play
    }

    pub(super) fn of(name: &str, record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::alone(name);
        play.more(record, answers);
        play
    }

    pub(super) fn greets(&mut self, session: &str) {
        let name = self.agent.kind().name();
        self.take(json!({
            "k":"hello", "agent":name, "session":session, "cwd":"/home/sam/shop", "settings":true,
            "start":{"resume":session}, "started":{"agentCapabilities":{"loadSession":true}},
        }));
        match name {
            "codex" => self.opens(session),
            "antigravity" => self.reply("session/load", json!({})),
            _ => {}
        }
    }

    /// Codex shows another conversation.
    pub(super) fn opens(&mut self, thread: &str) {
        self.open.retain(|call| call["m"] != "thread/resume");
        self.take(json!({"k":"note","m":"thread/started","p":{"thread":{
            "id":thread, "ephemeral":false, "cwd":"/home/sam/shop", "model":"small"
        }}}));
        self.reply("thread/resume", json!({}));
        self.reply("thread/turns/list", json!({"data":[]}));
    }

    /// What the server of Codex says about the conversation that it shows.
    pub(super) fn note(&mut self, method: &str, mut params: Value) {
        params["threadId"] = json!(self.agent.conversation().expect("a conversation"));
        self.take(json!({"k":"note","m":method,"p":params}));
    }

    pub(super) fn more(&mut self, record: &str, answers: &[ChatAnswer]) {
        let mut answers = answers.iter();
        for line in lines(record) {
            if let Some(words) = line["prompt"].as_str() {
                self.says(words);
            } else if line.get("stop").is_some() {
                self.stop();
            } else if let Some(recorded) = line.get("answer") {
                let answer = answers.next().expect("an answer for each question");
                assert_eq!(self.answer(answer).as_ref(), Some(&recorded["decision"]));
            } else if let Some(method) = line["to"].as_str() {
                self.answered(method, line.clone());
            } else {
                self.take(line);
            }
        }
        assert!(answers.next().is_none(), "an answer had no question");
    }

    pub(super) fn take(&mut self, event: Value) {
        self.agent.back(&mut self.chat);
        self.agent.apply(&mut self.chat, &event);
        self.sends();
    }

    pub(super) fn reply(&mut self, method: &str, result: Value) {
        self.answered(method, json!({"k":"reply", "r":result}));
    }

    pub(super) fn fail(&mut self, method: &str, message: &str) {
        self.answered(method, json!({"k":"reply", "e":{"message":message}}));
    }

    pub(super) fn answered(&mut self, method: &str, mut reply: Value) {
        let at = self.open.iter().position(|call| call["m"] == method);
        let call = self.open.remove(at.expect("the agent asked its server"));
        reply["n"] = call["n"].clone();
        self.take(reply);
    }

    /// What the link of the agent said about the last message that it got.
    pub(super) fn did(&mut self, mut outcome: Value) {
        outcome["k"] = json!("did");
        outcome["n"] = self.sent.last().expect("a message")["n"].clone();
        self.take(outcome);
    }

    /// The link of the agent collects what is there for it.
    pub(super) fn sends(&mut self) -> Vec<Value> {
        self.chat.does(self.agent.does());
        let commands = if self.chat.linked {
            self.agent.commands(&mut self.chat)
        } else {
            Vec::new()
        };
        self.chat.does(self.agent.does());
        self.goes(commands)
    }

    pub(super) fn goes(&mut self, commands: Vec<Value>) -> Vec<Value> {
        self.follow();
        let calls = commands.iter();
        let calls = calls.filter(|call| call["m"].is_string() && call["n"].is_u64());
        self.open.extend(calls.cloned());
        self.sent.extend(commands.iter().cloned());
        commands
    }

    pub(super) fn says(&mut self, words: &str) -> Vec<Value> {
        self.writes(words, false)
    }

    pub(super) fn writes(&mut self, words: &str, literal: bool) -> Vec<Value> {
        self.writes_as(Some(sam()), words, literal)
    }

    pub(super) fn writes_as(
        &mut self,
        by: Option<ChatPerson>,
        words: &str,
        literal: bool,
    ) -> Vec<Value> {
        let id = self
            .chat
            .enqueue(words.to_owned().into(), by, Vec::new(), literal);
        id.expect("room for a message");
        self.sends()
    }

    /// Somebody writes these words and waits for the answer. Gives what the chat calls them.
    pub(super) fn asks(&mut self, words: &str) -> String {
        let id = self
            .chat
            .enqueue(words.to_owned().into(), Some(sam()), Vec::new(), true)
            .expect("room for a message");
        self.chat.queue.goes_alone(&id);
        self.sends();
        id
    }

    /// What the agent said to a message, as soon as that is known.
    pub(super) fn answer_to(&self, message: &str) -> Option<Result<String, String>> {
        let says = self.agent.says_when_it_reads();
        let (said, _) = self.chat.said_to(message, says)?;
        Some(said.map_err(|why| why.to_string()))
    }

    /// How often the agent got these words.
    pub(super) fn got(&self, words: &str) -> usize {
        let sent = self.sent.iter();
        sent.filter(|sent| carries(sent, words)).count()
    }

    /// The agent reads words that it got, in the turn that runs or as the first of a new one.
    pub(super) fn reads(&mut self, words: &str) {
        let works = matches!(self.agent.does(), Doing::Works(_));
        let got = self.got_last(words);
        let (n, named) = (got["n"].clone(), named(got));
        match self.agent.kind().name() {
            "claude" => {
                if !works {
                    self.take(json!({"k":"turn"}));
                }
                self.take(json!({"k":"row","door":"prompt","n":n,"said":words,"uuid":words}));
            }
            "copilot" => self.take(json!({"k":"event","id":words,"type":"user.message",
                "data":{"content":words}})),
            "codex" => {
                if works {
                    self.reply("turn/steer", json!({}));
                } else {
                    self.reply("turn/start", json!({}));
                    self.note("turn/started", json!({"turn":{"id":words}}));
                }
                self.note(
                    "item/completed",
                    json!({"item":{"id":words,"clientId":named,"type":"userMessage",
                        "content":[{"type":"text","text":words}]}}),
                );
            }
            // It has no word for it. What it says next tells that it read them.
            _ => {}
        }
    }

    fn got_last(&self, words: &str) -> &Value {
        let got = self.sent.iter().rfind(|sent| carries(sent, words));
        got.expect("the agent has them")
    }

    /// The agent reads its record again, in which it has the messages that it got `before`. An old thread of Codex
    /// counts them.
    pub(super) fn recalls(&mut self, before: &Self, messages: &[&str]) {
        let messages = messages.iter();
        match self.agent.kind().name() {
            "claude" => {
                let rows = messages.map(|words| {
                    let row = json!({"k":"row","door":"prompt","id":words,"said":words});
                    json!({"uuid":words,"events":[row]})
                });
                self.take(json!({"k":"history","rows":rows.collect::<Value>()}));
            }
            "copilot" => {
                let events = messages.map(
                    |words| json!({"id":words,"type":"user.message","data":{"content":words}}),
                );
                self.take(json!({"k":"history","events":events.collect::<Value>()}));
            }
            _ => {
                let items = messages.enumerate().map(|(at, words)| {
                    json!({"id":format!("item-{at}"),"clientId":named(before.got_last(words)),
                        "type":"userMessage","content":[{"type":"text","text":words}]})
                });
                let turn =
                    json!({"id":"turn","status":"completed","items":items.collect::<Value>()});
                self.note("thread/reverted", json!({}));
                self.reply("thread/turns/list", json!({"data":[turn]}));
            }
        }
    }

    pub(super) fn says_back(&mut self, words: &str) {
        match self.agent.kind().name() {
            "claude" => self.take(json!({"k":"row","door":"response",
                "content":[{"type":"text","text":words}]})),
            "copilot" => self.take(json!({"k":"event","type":"assistant.message",
                "data":{"messageId":words,"content":words}})),
            "codex" => self.note(
                "item/completed",
                json!({"item":{"id":words,"type":"agentMessage","text":words}}),
            ),
            _ => self.note(
                "session/update",
                json!({"sessionId":"first","update":{"sessionUpdate":"agent_message_chunk",
                    "content":{"type":"text","text":words}}}),
            ),
        }
    }

    /// The turn of the agent is over.
    pub(super) fn rests(&mut self) {
        match self.agent.kind().name() {
            "claude" => self.take(json!({"k":"turnEnd","reason":"answer"})),
            "copilot" => self.take(json!({"k":"event","type":"session.idle","data":{}})),
            "codex" => self.note("turn/completed", json!({"turn":{"status":"completed"}})),
            _ => {
                let prompts = self.open.iter();
                let prompts = prompts.filter(|call| call["m"] == "session/prompt").count();
                for _ in 0..prompts {
                    self.reply("session/prompt", json!({"stopReason":"end_turn"}));
                }
            }
        }
    }

    /// Answers the first question. Gives what the agent hears, or `None` when the question does
    /// not take the answer.
    pub(super) fn answer(&mut self, answer: &ChatAnswer) -> Option<Value> {
        let ask = self.chat.asks.iter().next().expect("a question");
        let (waits, mut decision) = oneshot::channel();
        let ask = ask.id.clone();
        self.chat.asks.wait(&ask, waits);
        let shown = self.chat.asks.shown().remove(0).id;
        let taken = self.chat.answer(&shown, answer, Some(&sam()));
        self.sends();
        taken
            .expect("an open question")
            .then(|| decision.try_recv().unwrap_or_default())
    }

    pub(super) fn stop(&mut self) -> Vec<Value> {
        let command = self.agent.stop(&mut self.chat);
        let mut sent = self.goes(command.into_iter().collect());
        sent.extend(self.sends());
        sent
    }

    /// The link of the agent breaks, and another one takes over.
    pub(super) fn loses(&mut self) {
        self.agent.lost(&mut self.chat);
        self.agent.relinked();
        self.open.clear();
        self.follow();
    }

    pub(super) fn follow(&mut self) {
        let Some(update) = self.chat.take() else {
            return;
        };
        self.view.follow(&update);
        assert_eq!(
            self.view,
            self.chat.snapshot(),
            "the viewer has another chat"
        );
    }

    pub(super) fn tools(&self) -> Vec<&ChatTool> {
        self.view.items.iter().filter_map(ChatItem::tool).collect()
    }

    pub(super) fn command(&self) -> &Value {
        self.sent.last().expect("a command")
    }

    /// The messages that wait, and whether each came back to the person.
    pub(super) fn waiting(&self) -> Vec<(&str, bool)> {
        let waiting = self.view.queued.iter();
        waiting
            .map(|queued| (queued.text.as_str(), queued.refused.is_some()))
            .collect()
    }

    /// The words of the conversation: what people wrote, what the agent said, and how turns ended.
    pub(super) fn words(&self) -> Vec<&str> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Person { text, .. } | ChatBody::Text { text, .. } => Some(text.as_str()),
                ChatBody::Turn { end, .. } => Some(match end {
                    TurnEnd::Done => ".",
                    TurnEnd::Stopped => "stopped",
                    TurnEnd::Failed => "failed",
                    TurnEnd::Refused => "refused",
                }),
                _ => None,
            })
            .collect()
    }
}

impl ChatItem {
    pub(super) fn tool(&self) -> Option<&ChatTool> {
        match &self.body {
            ChatBody::Tool { tool } => Some(tool),
            _ => None,
        }
    }
}

impl ChatSnapshot {
    /// What an app does with an update.
    pub(super) fn follow(&mut self, update: &ChatUpdate) {
        assert_eq!(update.revision, self.revision + 1);
        self.revision = update.revision;
        for change in update.changes.iter().cloned() {
            match change {
                ChatChange::Insert { index, items } => {
                    self.items.splice(index as usize..index as usize, items);
                }
                ChatChange::Item { item } => match self.known(&item.id) {
                    Some(known) => *known = item,
                    None => self.items.push(item),
                },
                ChatChange::Text { id, text: more } => {
                    match self.known(&id).map(|item| &mut item.body) {
                        Some(ChatBody::Text { text, .. } | ChatBody::Reasoning { text, .. }) => {
                            text.push_str(&more);
                        }
                        other => panic!("more words for {other:?}"),
                    }
                }
                ChatChange::ToolText {
                    id,
                    text: more,
                    clip,
                } => {
                    let Some(ChatBody::Tool { tool }) = self.known(&id).map(|item| &mut item.body)
                    else {
                        panic!("no tool {id}");
                    };
                    let Some(ToolDetail::Plan { text } | ToolDetail::Command { output: text, .. }) =
                        &mut tool.detail
                    else {
                        panic!("the tool has no text");
                    };
                    text.push_str(&more);
                    if let Some(clip) = clip {
                        let units = text.encode_utf16().collect::<Vec<_>>();
                        let part = |units: &[u16]| String::from_utf16(units).expect("whole signs");
                        *text = part(&units[..clip.head as usize])
                            + &clip.separator
                            + &part(&units[units.len() - clip.tail as usize..]);
                    }
                }
                ChatChange::Remove { id } => self.items.retain(|item| item.id != id),
                ChatChange::Asks { asks } => self.asks = asks,
                ChatChange::Queued { queued } => self.queued = queued,
                ChatChange::Tasks { tasks } => self.tasks = tasks,
                ChatChange::Helpers { helpers } => self.helpers = helpers,
                ChatChange::Commands { commands } => self.commands = commands,
                ChatChange::Settings { settings } => self.settings = settings,
                ChatChange::Peers { peers } => self.peers = peers,
                ChatChange::Facts { facts } => self.facts = *facts,
                ChatChange::State { state, now } => (self.state, self.now) = (state, now),
                ChatChange::Reset { destination } => {
                    self.destination = destination;
                    self.items.clear();
                    self.rows.clear();
                    self.asks.clear();
                    self.tasks.clear();
                    self.helpers.clear();
                }
            }
        }
        if let Some(outline) = &update.outline {
            self.rows.truncate(outline.from as usize);
            self.rows.extend_from_slice(&outline.rows);
        }
    }

    pub(super) fn known(&mut self, id: &str) -> Option<&mut ChatItem> {
        self.items.iter_mut().find(|item| item.id == id)
    }
}

pub(super) fn sam() -> ChatPerson {
    ChatPerson {
        id: "sam".to_owned(),
        name: "Sam".to_owned(),
    }
}

pub(super) fn lines(record: &str) -> impl Iterator<Item = Value> {
    record
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of the record"))
}

/// The record until the first event of this kind, and that event.
pub(super) fn until(record: &str, kind: &str) -> (String, Value) {
    let at = lines(record)
        .position(|line| line["k"] == kind)
        .expect("the event");
    let before = record.lines().take(at).collect::<Vec<_>>().join("\n");
    (before, lines(record).nth(at).expect("the event"))
}

pub(super) fn json_of(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("JSON")
}

/// The name that the chat gave a message for Codex.
fn named(sent: &Value) -> Value {
    sent["p"]["clientUserMessageId"].clone()
}

fn carries(sent: &Value, words: &str) -> bool {
    json_of(sent).contains(json_of(&words).trim_matches('"'))
}
