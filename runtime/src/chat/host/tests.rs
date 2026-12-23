//! An agent gets what its link reported in real conversations (`fixtures`), and a viewer follows
//! each update.

use serde_json::{Value, json};

use tokio::sync::oneshot;

use super::{agent::Agent, room::ChatHandle, state::Chat, *};

macro_rules! record {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/chat/fixtures/",
            $name,
            ".jsonl"
        ))
    };
}

mod antigravity;
mod claude;
mod codex;
mod copilot;
mod form;
mod room;

const AGENTS: [&str; 4] = ["claude", "copilot", "codex", "antigravity"];

/// An agent, its chat, and a person who looks at it and writes.
struct Play {
    chat: Chat,
    agent: Box<dyn Agent>,
    view: ChatSnapshot,
    sent: Vec<Value>,
    open: Vec<Value>,
}

impl Play {
    fn alone(name: &str) -> Self {
        let chat = Chat::at_home(Some("/home/sam".to_owned()));
        Self {
            view: chat.snapshot(),
            chat,
            agent: agent::named(name).expect("an agent"),
            sent: Vec::new(),
            open: Vec::new(),
        }
    }

    /// The agent in its conversation "first".
    fn new(name: &str) -> Self {
        let mut play = Self::alone(name);
        play.greets("first");
        play
    }

    fn of(name: &str, record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::alone(name);
        play.more(record, answers);
        play
    }

    fn greets(&mut self, session: &str) {
        let name = self.agent.name();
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
    fn opens(&mut self, thread: &str) {
        self.open.retain(|call| call["m"] != "thread/resume");
        self.take(json!({"k":"note","m":"thread/started","p":{"thread":{
            "id":thread, "ephemeral":false, "cwd":"/home/sam/shop", "model":"small"
        }}}));
        self.reply("thread/resume", json!({}));
        self.reply("thread/turns/list", json!({"data":[]}));
    }

    /// What the server of Codex says about the conversation that it shows.
    fn note(&mut self, method: &str, mut params: Value) {
        params["threadId"] = json!(self.agent.conversation().expect("a conversation"));
        self.take(json!({"k":"note","m":method,"p":params}));
    }

    fn more(&mut self, record: &str, answers: &[ChatAnswer]) {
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

    fn take(&mut self, event: Value) {
        self.agent.back(&mut self.chat);
        self.agent.apply(&mut self.chat, &event);
        self.sends();
    }

    fn reply(&mut self, method: &str, result: Value) {
        self.answered(method, json!({"k":"reply", "r":result}));
    }

    fn fail(&mut self, method: &str, message: &str) {
        self.answered(method, json!({"k":"reply", "e":{"message":message}}));
    }

    fn answered(&mut self, method: &str, mut reply: Value) {
        let at = self.open.iter().position(|call| call["m"] == method);
        let call = self.open.remove(at.expect("the agent asked its server"));
        reply["n"] = call["n"].clone();
        self.take(reply);
    }

    /// What the link of the agent said about the last message that it got.
    fn did(&mut self, mut outcome: Value) {
        outcome["k"] = json!("did");
        outcome["n"] = self.sent.last().expect("a message")["n"].clone();
        self.take(outcome);
    }

    /// The link of the agent collects what is there for it.
    fn sends(&mut self) -> Vec<Value> {
        self.chat.does(self.agent.does());
        let commands = if self.chat.linked {
            self.agent.commands(&mut self.chat)
        } else {
            Vec::new()
        };
        self.chat.does(self.agent.does());
        self.goes(commands)
    }

    fn goes(&mut self, commands: Vec<Value>) -> Vec<Value> {
        self.follow();
        let calls = commands.iter();
        let calls = calls.filter(|call| call["m"].is_string() && call["n"].is_u64());
        self.open.extend(calls.cloned());
        self.sent.extend(commands.iter().cloned());
        commands
    }

    fn says(&mut self, words: &str) -> Vec<Value> {
        self.writes(words, false)
    }

    fn writes(&mut self, words: &str, literal: bool) -> Vec<Value> {
        let id = self
            .chat
            .enqueue(words.to_owned().into(), Some(sam()), Vec::new(), literal);
        id.expect("room for a message");
        self.sends()
    }

    /// Answers the first question. Gives what the agent hears, or `None` when the question does
    /// not take the answer.
    fn answer(&mut self, answer: &ChatAnswer) -> Option<Value> {
        let ask = self.chat.asks.iter().next().expect("a question");
        let (waits, mut decision) = oneshot::channel();
        let ask = ask.id.clone();
        self.chat.asks.wait(&ask, waits);
        let shown = self.chat.asks.shown().remove(0).id;
        let taken = self.chat.answer(&shown, answer, &sam());
        self.sends();
        taken
            .expect("an open question")
            .then(|| decision.try_recv().unwrap_or_default())
    }

    fn stop(&mut self) -> Vec<Value> {
        let command = self.agent.stop(&mut self.chat);
        let mut sent = self.goes(command.into_iter().collect());
        sent.extend(self.sends());
        sent
    }

    /// The link of the agent breaks, and another one takes over.
    fn loses(&mut self) {
        self.agent.lost(&mut self.chat);
        self.agent.relinked();
        self.open.clear();
        self.follow();
    }

    fn follow(&mut self) {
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

    fn tools(&self) -> Vec<&ChatTool> {
        self.view.items.iter().filter_map(ChatItem::tool).collect()
    }

    fn command(&self) -> &Value {
        self.sent.last().expect("a command")
    }

    /// The messages that wait, and whether each came back to the person.
    fn waiting(&self) -> Vec<(&str, bool)> {
        let waiting = self.view.queued.iter();
        waiting
            .map(|queued| (queued.text.as_str(), queued.refused.is_some()))
            .collect()
    }

    /// The words of the conversation: what people wrote, what the agent said, and how turns ended.
    fn words(&self) -> Vec<&str> {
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
    fn tool(&self) -> Option<&ChatTool> {
        match &self.body {
            ChatBody::Tool { tool } => Some(tool),
            _ => None,
        }
    }
}

impl ChatSnapshot {
    /// What an app does with an update.
    fn follow(&mut self, update: &ChatUpdate) {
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

    fn known(&mut self, id: &str) -> Option<&mut ChatItem> {
        self.items.iter_mut().find(|item| item.id == id)
    }
}

fn sam() -> ChatPerson {
    ChatPerson {
        id: "sam".to_owned(),
        name: "Sam".to_owned(),
    }
}

fn lines(record: &str) -> impl Iterator<Item = Value> {
    record
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of the record"))
}

/// The record until the first event of this kind, and that event.
fn until(record: &str, kind: &str) -> (String, Value) {
    let at = lines(record)
        .position(|line| line["k"] == kind)
        .expect("the event");
    let before = record.lines().take(at).collect::<Vec<_>>().join("\n");
    (before, lines(record).nth(at).expect("the event"))
}

fn json_of(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).expect("JSON")
}

#[test]
fn the_reply_replay_matches_the_reconnected_transcript() {
    let mut frames = record!("clients/replies")
        .lines()
        .map(|line| serde_json::from_str::<ChatFrame>(line).unwrap());
    let Some(ChatFrame::Snapshot(mut view)) = frames.next() else {
        panic!("the replay needs an opening snapshot")
    };
    let mut reconnected = false;
    for frame in frames {
        match frame {
            ChatFrame::Update(update) => view.follow(&update),
            ChatFrame::Snapshot(next) if !reconnected => {
                assert_eq!(view, next);
                reconnected = true;
            }
            ChatFrame::Snapshot(next) => view = next,
            _ => panic!("expected a transcript frame"),
        }
        assert_eq!(view.rows, rows::rows(&view.items, view.state));
    }
    assert!(reconnected);
}

#[test]
fn a_permission_shows_the_whole_command_or_is_left_to_the_agent() {
    let (before, mut request) = until(record!("antigravity/allow"), "request");
    let long = format!("printf '{}終'\nprintf final", "x".repeat(MOST_TARGET));
    let too_long = format!("{}💬", "x".repeat(MOST_OUTPUT - 1));
    for (command, asks) in [
        ("pwd\ndate\nls\nprintf final", true),
        (&*long, true),
        (&*too_long, false),
    ] {
        let mut claude = Play::new("claude");
        claude.take(json!({"k":"ask","ask":"a","tool":"Bash","input":{"command":command}}));
        let mut copilot = Play::new("copilot");
        copilot.take(json!({"k":"event","type":"tool.execution_start","data":{
            "toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}
        }}));
        copilot.take(json!({"k":"ask","ask":"once","request":{
            "kind":"shell","toolCallId":"a","fullCommandText":command
        }}));
        let mut antigravity = Play::of("antigravity", &before, &[]);
        request["p"]["toolCall"]["rawInput"]["CommandLine"] = json!(command);
        antigravity.take(request.clone());
        for play in [claude, copilot, antigravity] {
            let shown = play.view.asks.first().map(|ask| match &ask.body {
                AskBody::Permission { tool, .. } => tool.detail.clone(),
                other => panic!("{other:?}"),
            });
            let whole = ToolDetail::Command {
                command: command.to_owned(),
                output: String::new(),
                background: false,
            };
            assert_eq!(shown, asks.then_some(Some(whole)), "{}", play.agent.name());
        }
    }
}

#[test]
fn a_full_list_of_questions_keeps_the_first_and_leaves_the_rest_to_the_agent() {
    for (name, record, kind, key) in [
        ("claude", record!("claude/always"), "ask", "ask"),
        ("copilot", record!("copilot/always"), "ask", "ask"),
        ("codex", record!("codex/session"), "request", "id"),
        ("antigravity", record!("antigravity/allow"), "request", "id"),
    ] {
        let (before, mut request) = until(record, kind);
        let mut play = Play::of(
            name,
            if name == "codex" {
                record!("codex/start")
            } else {
                ""
            },
            &[],
        );
        play.more(&before, &[]);
        for n in 0..=MOST_ASKS {
            request[key] = json!(n.to_string());
            play.take(request.clone());
        }
        assert_eq!(play.view.asks.len(), MOST_ASKS, "{name}");
        let second = play.view.asks[1].id.clone();
        assert!(play.answer(&ChatAnswer::Allow).is_some());
        assert_eq!(play.view.asks[0].id, second, "{name}");
        play.take(request.clone());
        assert_eq!(
            play.view.asks.len(),
            MOST_ASKS,
            "{name}: the agent asks again"
        );
    }
}

#[test]
fn what_an_agent_keeps_to_itself_never_reaches_the_chat() {
    let mut codex = Play::new("codex");
    codex.note("turn/started", json!({"turn":{"id":"now"}}));
    for item in [
        json!({"id":"r","type":"reasoning","summary":["Shown."],"content":["private"]}),
        json!({"id":"h","type":"agentMessage","text":"private",
            "moderation":{"moderated":true,"display":{"version":1,"mode":"hide"}}}),
        json!({"id":"m","type":"mcpToolCall","server":"docs","tool":"find","status":"completed",
            "arguments":{"query":"Shown.","headers":{"Authorization":"private"},"_meta":{"token":"private"}},
            "result":{"content":[{"type":"text","text":"Shown."},
                {"type":"text","text":"private","annotations":{"audience":["assistant"]}},
                {"type":"text","text":"{\"access_token\":\"private\"}"},
                {"type":"resource","resource":{"blob":"private"}}],
                "structuredContent":{"name":"private"}}}),
        json!({"id":"w","type":"webSearch","query":"Shown.","results":[
            {"url":"https://docs.example/fonts"},{"url":"file:///private"},{"url":"http://127.0.0.1/private"},
            {"url":"https://person:private@docs.example"},{"url":"https://docs.example/?access_token=private"},
            {"url":"https://docs.example/#token=private"}]}),
    ] {
        codex.note("item/completed", json!({"turnId":"now","item":item}));
    }
    codex.note(
        "item/reasoning/textDelta",
        json!({"itemId":"r","delta":"private"}),
    );
    codex.take(
        json!({"k":"request","m":"item/tool/requestUserInput","id":7,"p":{
            "threadId":"first","questions":[{"id":"key","isSecret":true,"question":"private"}]
        }}),
    );
    assert_eq!(codex.view.asks[0].body, AskBody::Terminal);

    let mut copilot = Play::new("copilot");
    for event in [
        json!({"type":"tool.execution_start","data":{"toolCallId":"c","toolName":"bash",
            "mcpToolName":"find","mcpServerName":"docs",
            "arguments":{"query":"Shown.","command":"private","headers":{"Authorization":"private"}}}}),
        json!({"type":"tool.execution_complete","data":{"toolCallId":"c","success":false,
            "error":{"message":"Shown.","data":"private"},"result":{"structuredContent":{"query":"private"}}}}),
        json!({"type":"assistant.reasoning","agent":"helper","data":{"reasoningId":"r","content":"private"}}),
    ] {
        let mut event = event;
        event["k"] = json!("event");
        copilot.take(event);
    }

    let mut claude = Play::new("claude");
    claude.take(json!({"k":"row","door":"response","uuid":"one","content":[
        {"type":"redacted_thinking","data":"private"},{"type":"text","text":"Shown."}
    ]}));
    claude.take(
        json!({"k":"row","door":"response","agent":"helper","uuid":"two","content":[
            {"type":"thinking","text":"private"}
        ]}),
    );

    for play in [codex, copilot, claude] {
        let shown = json_of(&play.view);
        assert!(
            shown.contains("Shown.") && !shown.contains("private"),
            "{shown}"
        );
    }
}

#[test]
fn a_message_waits_for_its_own_conversation_when_the_agent_comes_back() {
    for name in AGENTS {
        for session in ["first", "second"] {
            let mut play = Play::new(name);
            let key = play
                .view
                .facts
                .draft_key
                .clone()
                .expect("a key for the draft");
            play.loses();
            let id = play
                .chat
                .enqueue("For the first".to_owned().into(), None, Vec::new(), false)
                .expect("room");
            let same = session == "first";
            play.greets(session);
            assert_eq!(
                play.view.facts.draft_key == Some(key),
                same,
                "{name} {session}"
            );
            let went = play
                .sent
                .iter()
                .filter(|sent| json_of(sent).contains("For the first"));
            assert_eq!(went.count(), usize::from(same), "{name} {session}");
            let came_back = play.view.queued.iter().any(|queued| {
                queued.id == id && queued.refused.is_some() && queued.given.is_none()
            });
            assert_eq!(came_back, !same, "{name} {session}");
        }
    }
}

#[test]
fn a_message_that_the_agent_may_have_goes_back_to_the_person_and_not_out_again() {
    for name in AGENTS {
        let mut play = Play::new(name);
        if name == "antigravity" {
            play.says("Begin");
        }
        assert_eq!(play.says("Once").len(), 1, "{name}");
        play.loses();
        assert_eq!(play.waiting(), [("Once", true)], "{name}");
        play.greets("first");
        play.says("Next");
        let sent = play.sent.iter().map(json_of).collect::<Vec<_>>();
        let times = |words: &str| sent.iter().filter(|sent| sent.contains(words)).count();
        assert_eq!((times("Once"), times("Next")), (1, 1), "{name}");
        assert_eq!(
            play.view.queued[0].text, "Once",
            "{name}: the person still sees it"
        );
    }
}

#[test]
fn steps_give_way_to_the_conversation_and_a_snapshot_fits_the_pipe() {
    let mut play = Play::alone("codex");
    let step = || ChatBody::Tool {
        tool: Box::new(ChatTool::new("look", ToolKind::Read, ToolState::Done)),
    };
    let source = ChatSource {
        label: "Reference".into(),
        url: "https://example.org".into(),
    };
    let live = play.chat.push(1, agent::answer("Live", false));
    play.follow();
    play.chat.restore_history(|history| {
        history.chat.push(0, agent::person("Asked first", None));
        let reply = history.chat.push(0, agent::answer("Said first", false));
        history.chat.set_sources(&reply, 0, vec![source]);
        history.after(&live);
        history.chat.push(2, agent::answer("Said next", false));
        for _ in 0..MOST_STEPS {
            history.chat.push(3, step());
        }
    });
    for _ in 0..240 {
        play.chat.push(4, step());
        play.chat
            .push(4, agent::reasoning(&"a".repeat(MOST_TEXT), false));
        play.follow();
    }
    assert_eq!(
        play.words(),
        ["Asked first", "Said first", "Live", "Said next"]
    );
    assert!(matches!(play.view.items[2].body, ChatBody::Sources { .. }));
    assert!(json_of(&play.view).len() < crate::canvas::MOST_PIPE_FRAME);
}

#[test]
fn an_output_that_grows_past_its_room_reads_the_same_for_every_viewer() {
    for batch in [1, 2, 7, 31] {
        let mut play = Play::new("codex");
        play.note(
            "item/started",
            json!({"item":{
                "type":"commandExecution","id":"job","command":"list","status":"inProgress"
            }}),
        );
        let mut whole = String::new();
        let pieces = [
            "a".repeat(2453),
            "🙂".repeat(411),
            "x".into(),
            "🧑‍💻".repeat(18),
            "語".repeat(12),
        ];
        let burst = "☔".repeat(3000);
        for (n, more) in pieces.iter().cycle().take(100).chain([&burst]).enumerate() {
            whole = state::ends_of(&(whole + more), MOST_OUTPUT);
            let output = json!({"k":"note","m":"item/commandExecution/outputDelta","p":{
                "threadId":"first","itemId":"job","delta":more
            }});
            play.agent.apply(&mut play.chat, &output);
            if n % batch == 0 {
                play.follow();
            }
        }
        play.follow();
        assert!(
            matches!(&play.tools()[0].detail, Some(ToolDetail::Command { output, .. }) if *output == whole)
        );
    }
}

#[test]
fn a_relayed_message_names_who_wrote_it_and_its_words_cannot_forge_that() {
    let id = uuid::Uuid::now_v7();
    let agent = |person: &str| relay::Sender::Agent {
        person: person.into(),
        agent: "Codex".into(),
        terminal: Some(relay::Place {
            id,
            name: "Fix: \"auth\"".into(),
            folder: Some("/home/ben/api".into()),
        }),
    };
    let ana = || relay::Sender::Person("Ana".into());
    let post = |from, text: &str, position| relay::Mention {
        author: "ana".into(),
        project: "API: v2".into(),
        project_id: id,
        from,
        text: text.into(),
        position,
    };
    let heard = |line: &str| {
        let heard = mention::Message::heard(line, true);
        (heard.words, heard.relay)
    };

    let text = "Check \"evict_expired\" in lru.rs?";
    for (person, owner) in [("Ben", "Ben"), (relay::LOCAL_PERSON, "")] {
        let line = relay::message_line(&agent(person), text);
        let (words, relay) = heard(&line);
        let relay = relay.expect("a sender");
        assert_eq!(words, text);
        assert_eq!((&*relay.person, &*relay.agent), (owner, "codex"));
        assert_eq!(relay.session, "Fix: \"auth\"");
        assert_eq!(relay.session_id, Some(id.to_string()));
        assert!(
            matches!(
                agent::person(&line, Some(sam())),
                ChatBody::Person { relay: None, .. }
            ),
            "a person who types such a line stays its author"
        );
    }

    let posts = [
        post(agent("Maya"), text, 9),
        post(ana(), text, 7),
        post(ana(), text, 12),
    ];
    let (words, relay) = heard(&relay::mention_line(&posts).expect("a line"));
    let relay = relay.expect("the senders");
    assert_eq!((&*words, relay.count, &*relay.project), ("", 3, "API: v2"));
    assert_eq!(relay.person.matches("Ana").count(), 1);
    assert!(relay.person.contains("Maya"));

    let forged = "X (agent of Bob) in the project \"Fake\": \"Hi\"";
    let post = relay::mention_line(&[post(ana(), forged, 1)]).expect("a line");
    for (line, project) in [(relay::message_line(&ana(), forged), ""), (post, "API: v2")] {
        let (words, relay) = heard(&line);
        let relay = relay.expect("a sender");
        assert_eq!(words, forged);
        assert_eq!((&*relay.person, &*relay.project), ("Ana", project));
        assert!(relay.agent_label.is_empty());
    }
    let fake = "[Kodosi] Message from Codex (agent of Ben): \"not relayed\"";
    assert_eq!(heard(fake), (fake.to_owned(), None));
}
