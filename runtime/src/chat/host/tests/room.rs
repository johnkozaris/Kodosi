use std::{path::PathBuf, slice, sync::Arc, time::Duration};

use base64::Engine as _;
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    agents,
    chat::{
        MOST_MESSAGE,
        facts::ChatPeer,
        frames::{ChatFrame, ChatRequest, ChatSentFile, ChatSnapshot},
        items::ChatPerson,
        questions::{ChatAnswer, ChatAsk},
    },
    pipe::PipeEnds,
};

use super::*;

/// The chat of a session with the link of its agent, and Sam, who looks at it.
struct Room {
    chat: ChatHandle,
    link: &'static str,
    batch: u64,
    sam: PipeEnds,
}

fn pat() -> ChatPerson {
    ChatPerson {
        id: "pat".to_owned(),
        name: "Pat".to_owned(),
    }
}

async fn frame(ends: &mut PipeEnds) -> ChatFrame {
    let frame = tokio::time::timeout(Duration::from_secs(5), ends.receiver.recv());
    let frame = frame.await.expect("a frame in time").expect("an open pipe");
    serde_json::from_slice(&frame).expect("a frame of the chat")
}

async fn send(ends: &PipeEnds, request: &ChatRequest) {
    let request = json_of(request).into_bytes();
    ends.sender.send(request).await.expect("an open pipe");
}

fn message(destination: &str, id: &str, text: &str) -> ChatRequest {
    ChatRequest::Send {
        destination: destination.to_owned(),
        id: id.to_owned(),
        text: text.to_owned(),
        prompt_for: None,
        waits: false,
        literal: false,
        pictures: Vec::new(),
        files: Vec::new(),
    }
}

/// A message for Copilot whose sender waits for the answer.
fn question(destination: &str, id: &str, text: &str) -> ChatRequest {
    let mut question = message(destination, id, text);
    if let ChatRequest::Send {
        prompt_for, waits, ..
    } = &mut question
    {
        (*prompt_for, *waits) = (Some(agents::Agent::Copilot), true);
    }
    question
}

/// What somebody hears who waits for the answer to a message.
async fn answered(ends: &mut PipeEnds) -> (String, String, Vec<String>, Option<String>) {
    loop {
        if let ChatFrame::Answered {
            id,
            text,
            shown,
            failure,
        } = frame(ends).await
        {
            return (id, text, shown, failure.map(|why| why.to_string()));
        }
    }
}

fn copilot(kind: &str, data: Value) -> Value {
    json!({"k":"event","type":kind,"data":data})
}

fn with_file(mut message: ChatRequest) -> ChatRequest {
    if let ChatRequest::Send { files, .. } = &mut message {
        files.push(ChatSentFile {
            name: "notes.txt".into(),
            data: crate::pipe::BASE64.encode("abc"),
        });
    }
    message
}

fn hello(agent: &str, session: &str) -> Vec<Value> {
    vec![json!({"k":"hello","agent":agent,"session":session,"settings":true})]
}

impl Room {
    async fn of(agent: &str) -> Self {
        Self::keeping(agent, None, None).await
    }

    async fn keeping(
        agent: &str,
        files: Option<PathBuf>,
        peers: Option<watch::Receiver<mention::Peers>>,
    ) -> Self {
        let chat = ChatHandle::spawn("room".into(), peers, files, None, Arc::default());
        let sam = chat.attach(Some(sam())).await.unwrap();
        let mut room = Self {
            chat,
            link: "",
            batch: 0,
            sam,
        };
        assert!(room.relink("one", hello(agent, "first")).await);
        room.reads().await;
        room
    }

    async fn relink(&mut self, link: &'static str, hello: Vec<Value>) -> bool {
        (self.link, self.batch) = (link, 0);
        self.hears(hello).await
    }

    async fn hears(&mut self, events: Vec<Value>) -> bool {
        self.batch += 1;
        let link = self.link.to_owned();
        self.chat.hear(link, self.batch, events, None).await
    }

    /// What there is for the agent.
    async fn commands(&self) -> Vec<Value> {
        let next = self.chat.next(self.link.into()).await;
        let next = tokio::time::timeout(Duration::from_secs(5), next).await;
        next.expect("commands in time").expect("the chat follows")
    }

    async fn decision(&self, link: &str, ask: &str) -> oneshot::Receiver<Value> {
        self.chat.decision(link.into(), ask.into()).await
    }

    /// The chat as someone who opens it now sees it.
    async fn seen(&self) -> Box<ChatSnapshot> {
        let mut other = self.chat.attach(Some(pat())).await.unwrap();
        match frame(&mut other).await {
            ChatFrame::Snapshot(snapshot) => snapshot,
            other => panic!("{other:?}"),
        }
    }

    /// Sam's app reads until it has the chat as it is now.
    async fn reads(&mut self) {
        let now = self.seen().await.revision;
        loop {
            let revision = match frame(&mut self.sam).await {
                ChatFrame::Snapshot(snapshot) => snapshot.revision,
                ChatFrame::Update(update) => update.revision,
                _ => continue,
            };
            if revision == now {
                return;
            }
        }
    }

    /// Sends a message, and says why it was refused.
    async fn sends(&mut self, request: &ChatRequest) -> Option<String> {
        send(&self.sam, request).await;
        loop {
            if let ChatFrame::Sent { refusal, .. } = frame(&mut self.sam).await {
                return refusal.map(|refusal| refusal.to_string());
            }
        }
    }

    /// Sam says something in the conversation that the chat shows now.
    async fn says(&mut self, text: &str) {
        let id = uuid::Uuid::now_v7().to_string();
        let message = message(&self.seen().await.destination, &id, text);
        assert_eq!(self.sends(&message).await, None);
    }
}

#[tokio::test]
async fn an_agent_reaches_the_chat_of_its_session_at_the_addresses_that_the_session_names() {
    use tokio::io::{AsyncRead, AsyncWrite};

    async fn greets(mut stream: impl AsyncRead + AsyncWrite + Unpin, session: uuid::Uuid) -> u16 {
        let body = json!({
            "terminal": session.to_string(), "link": "greeting",
            "batch": 1, "events": hello("claude", "first"),
        });
        let answer = http::ask(&mut stream, "/v1/events", &body).await;
        answer.expect("an answer").0
    }

    let root = tempfile::tempdir().unwrap();
    let links = Links::serve(root.path()).await;
    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let address = |variable| {
        let mut named = chat.variables.iter();
        Some(named.find(|(name, _)| *name == variable)?.1.as_str())
    };
    let file = std::path::Path::new(address(LINK_VARIABLE).expect("a socket file"));
    let stream = || async { kodosi_os::ipc::connect_file(file).await.unwrap() };
    assert_eq!(greets(stream().await, uuid::Uuid::now_v7()).await, 404);
    assert!(chat.handle.linked().borrow().is_none());
    assert_eq!(greets(stream().await, session).await, 204);
    let mut linked = chat.handle.linked();
    linked
        .wait_for(Option::is_some)
        .await
        .expect("the chat follows the agent");
    assert_eq!(address(PIPE_VARIABLE).is_some(), cfg!(windows));
    #[cfg(windows)]
    {
        let pipe = tokio::net::windows::named_pipe::ClientOptions::new();
        let pipe = pipe.open(address(PIPE_VARIABLE).unwrap()).unwrap();
        assert_eq!(greets(pipe, session).await, 204);
    }
    links.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_session_s_own_program_names_the_conversation_that_its_app_shows() {
    let room = Room::of("claude").await;
    let shows = |program| {
        room.chat
            .shows(Some("shown".to_owned()), None, Some(program))
    };
    room.chat
        .runs_in(Some(40), mpsc::channel(1).0, watch::channel(false).1)
        .await;
    shows(41).await;
    assert_eq!(room.chat.app_conversation().await, None);
    shows(40).await;
    assert_eq!(room.chat.app_conversation().await.as_deref(), Some("shown"));
}

#[tokio::test]
async fn taking_a_command_back_closes_its_view_and_answers_no_question() {
    let mut room = Room::of("claude").await;
    let (press, mut pressed) = mpsc::channel(1);
    room.chat
        .runs_in(None, press, watch::channel(false).1)
        .await;
    room.says("/theme").await;
    assert_eq!(room.commands().await[0]["text"], "/theme");
    room.hears(vec![json!({"k":"waits","n":1})]).await;
    let id = room.seen().await.queued[0].id.clone();
    for (event, closes) in [
        (
            json!({"k":"ask","ask":"a","tool":"Bash","input":{"command":"date"}}),
            false,
        ),
        (json!({"k":"releaseAsk","ask":"a"}), true),
    ] {
        room.hears(vec![event]).await;
        send(&room.sam, &ChatRequest::Unqueue { id: id.clone() }).await;
        room.says("Next").await;
        let escape = pressed.try_recv();
        let escaped = escape.is_ok_and(|press| matches!(press.key, Key::Escape));
        assert_eq!(escaped, closes);
    }
}

#[tokio::test]
async fn a_prompt_for_one_agent_reaches_no_other_and_stays_text() {
    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let text = "  /plan @another\n  keep this line\t ";
    for (agent, refused) in [
        (agents::Agent::Claude, true),
        (agents::Agent::Copilot, false),
    ] {
        let mut saved = message(&destination, agent.name(), text);
        if let ChatRequest::Send { prompt_for, .. } = &mut saved {
            *prompt_for = Some(agent);
        }
        assert_eq!(room.sends(&saved).await.is_some(), refused);
        assert_eq!(
            room.chat.prompt(agent, "/notes".into()).await.is_err(),
            refused
        );
    }
    let text = text.trim();
    assert_eq!(
        room.commands().await,
        [json!({"do":"prompt","n":1,"text":text})]
    );
    room.hears(vec![
        json!({"k":"event","type":"user.message","data":{"content":text}}),
        json!({"k":"event","type":"session.idle"}),
    ])
    .await;
    assert_eq!(
        room.commands().await,
        [json!({"do":"prompt","n":2,"text":"/notes"})]
    );
}

#[tokio::test]
async fn one_who_waits_for_an_answer_hears_the_last_words_of_the_turn_that_read_the_message() {
    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let asks = async |room: &mut Room, id: &str, text: &str| {
        let mut question = message(&destination, id, text);
        if let ChatRequest::Send { prompt_for, .. } = &mut question {
            *prompt_for = Some(agents::Agent::Copilot);
        }
        assert_eq!(room.sends(&question).await, None);
        send(&room.sam, &ChatRequest::AwaitAnswer { id: id.into() }).await;
    };
    let heard = async |room: &mut Room| loop {
        if let ChatFrame::Answered {
            id, text, failure, ..
        } = frame(&mut room.sam).await
        {
            break (id, text, failure.map(|failure| failure.to_string()));
        }
    };
    let event = |kind: &str, data: Value| json!({"k":"event","type":kind,"data":data});
    let says =
        |id: &str, text: &str| event("assistant.message", json!({"messageId":id,"content":text}));

    asks(&mut room, "whale", "What is this?").await;
    room.commands().await;
    room.hears(vec![
        event("user.message", json!({"content":"What is this?"})),
        says("a", "I look at it."),
        event(
            "tool.execution_start",
            json!({"toolCallId":"t","toolName":"view","arguments":{"path":"/a"}}),
        ),
        event(
            "tool.execution_complete",
            json!({"toolCallId":"t","success":true,"result":{"content":""}}),
        ),
        says("b", "A whale."),
        event("session.idle", json!({})),
    ])
    .await;
    let answer = ("whale".to_owned(), "A whale.".to_owned(), None);
    assert_eq!(heard(&mut room).await, answer);
    send(&room.sam, &ChatRequest::AwaitAnswer { id: "whale".into() }).await;
    assert_eq!(
        heard(&mut room).await,
        answer,
        "after another connection too"
    );

    asks(&mut room, "back", "And this?").await;
    assert_eq!(room.seen().await.queued.len(), 1);
    send(&room.sam, &ChatRequest::LetGo { id: "back".into() }).await;
    let (id, text, failure) = heard(&mut room).await;
    assert_eq!((id.as_str(), text.as_str()), ("back", ""));
    assert!(room.seen().await.queued.is_empty());
    assert!(
        failure.is_some(),
        "a message that was taken back has no answer"
    );

    asks(&mut room, "full", "Once more?").await;
    let given = room.commands().await.remove(0);
    let refusal = json!({"k":"did","n":given["n"],"error":"No quota"});
    room.hears(vec![refusal]).await;
    let (id, _, failure) = heard(&mut room).await;
    assert_eq!(
        (id.as_str(), failure.as_deref()),
        ("full", Some("No quota"))
    );
    assert!(
        room.seen().await.queued.is_empty(),
        "who asked has the words, so they do not go out with the next ones too"
    );
}

#[tokio::test]
async fn two_questions_at_once_get_their_own_answers_and_their_own_drawings() {
    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let mut pat = room.chat.attach(Some(pat())).await.unwrap();
    for (id, ends) in [("whale", &room.sam), ("shark", &pat)] {
        send(ends, &question(&destination, id, id)).await;
        send(ends, &ChatRequest::AwaitAnswer { id: id.into() }).await;
        while room
            .seen()
            .await
            .queued
            .iter()
            .all(|queued| queued.text != id)
        {}
    }
    let mut commands = room.commands().await;
    for (n, id) in [(1, "whale"), (2, "shark")] {
        let prompt = json!({"do":"prompt","n":n,"text":id});
        assert_eq!(commands, [prompt], "in a turn of its own");
        let next = room.chat.next(room.link.into()).await;
        room.hears(vec![copilot("user.message", json!({"content":id}))])
            .await;
        let (key, name) = (format!("/{id}.ink.svg"), format!("{id}.ink.svg"));
        room.chat
            .canvas_files(destination.clone(), vec![(key, name)])
            .await;
        let says = json!({"messageId":id,"content":format!("A {id}.")});
        room.hears(vec![
            copilot("assistant.message", says),
            copilot("session.idle", json!({})),
        ])
        .await;
        if id == "whale" {
            commands = next.await.expect("the chat follows");
        }
    }
    for (id, ends) in [("whale", &mut room.sam), ("shark", &mut pat)] {
        let shown = vec![format!("/{id}.ink.svg")];
        let answer = (id.to_owned(), format!("A {id}."), shown, None);
        assert_eq!(answered(ends).await, answer);
    }
}

/// Nobody waits for the answer to this message any more.
async fn let_go(ends: &mut PipeEnds, id: &str) {
    send(ends, &ChatRequest::LetGo { id: id.into() }).await;
    let (answered, text, _, failure) = answered(ends).await;
    assert_eq!((answered.as_str(), text.as_str()), (id, ""));
    assert!(failure.is_some(), "no answer comes");
}

#[tokio::test]
async fn a_question_that_was_taken_back_goes_nowhere_also_when_it_comes_later() {
    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let mut pat = room.chat.attach(Some(pat())).await.unwrap();
    // Its picture took longer than the way of the next connection.
    let_go(&mut pat, "late").await;
    let late = question(&destination, "late", "What is this?");
    assert_eq!(room.sends(&late).await, None);
    assert!(room.seen().await.queued.is_empty());
}

#[tokio::test]
async fn a_turn_ends_with_the_question_that_it_is_about_unless_a_person_wrote_in_it() {
    let reads = |text: &str| vec![copilot("user.message", json!({"content":text}))];
    let stop = json!({"do":"stop","back":[]});
    for has_read in [true, false] {
        let mut room = Room::of("copilot").await;
        let whale = question(&room.seen().await.destination, "whale", "What is this?");
        assert_eq!(room.sends(&whale).await, None);
        assert_eq!(room.commands().await[0]["text"], "What is this?");
        if has_read {
            room.hears(reads("What is this?")).await;
        }
        let_go(&mut room.sam, "whale").await;
        if !has_read {
            room.hears(reads("What is this?")).await;
        }
        assert_eq!(room.commands().await, slice::from_ref(&stop));
    }
    for has_read in [true, false] {
        let mut room = Room::of("copilot").await;
        let whale = question(&room.seen().await.destination, "whale", "What is this?");
        assert_eq!(room.sends(&whale).await, None);
        room.commands().await;
        room.hears(reads("What is this?")).await;
        room.says("And the boat?").await;
        assert_eq!(room.commands().await[0]["text"], "And the boat?");
        if has_read {
            room.hears(reads("And the boat?")).await;
        }
        let_go(&mut room.sam, "whale").await;
        if !has_read {
            room.hears(reads("And the boat?")).await;
        }
        room.says("And the sea?").await;
        assert_eq!(room.commands().await[0]["text"], "And the sea?");
    }
}

#[tokio::test]
async fn a_message_that_is_sent_once_more_after_many_others_arrives_once() {
    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let first = message(&destination, "first", "Say it once");
    assert_eq!(room.sends(&first).await, None);
    for n in 0..100 {
        let id = room.seen().await.queued.remove(0).id;
        send(&room.sam, &ChatRequest::Unqueue { id }).await;
        room.says(&format!("Another {n}")).await;
    }
    assert_eq!(room.sends(&first).await, None);
    let queued = room.seen().await.queued;
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].text, "Another 99");
}

#[tokio::test]
async fn delayed_controls_do_not_reach_a_new_conversation_or_interrupt_its_next_turn() {
    let peer = Peer::new(
        ChatPeer {
            terminal: "other".into(),
            name: "Review".into(),
            agent: "codex".into(),
            place: String::new(),
        },
        agents::Agent::Codex,
    );
    let (_peers, peers) = watch::channel(Arc::new(vec![peer]));
    let mut room = Room::keeping("claude", None, Some(peers)).await;
    let setting = json!({"k":"settings","rows":[
        {"key":"mode","kind":"choice","value":"ask","options":["ask","auto"]}
    ]});
    let settings = |chat: &ChatSnapshot| ChatRequest::Settings {
        destination: chat.destination.clone(),
    };
    let stop = |chat: &ChatSnapshot| ChatRequest::Stop {
        destination: chat.destination.clone(),
        revision: chat.revision,
    };
    let set = |chat: &ChatSnapshot| ChatRequest::Set {
        destination: chat.destination.clone(),
        key: "mode".into(),
        value: "auto".into(),
    };
    let hand_off = |chat: &ChatSnapshot| ChatRequest::HandOff {
        destination: chat.destination.clone(),
        terminal: "other".into(),
    };

    room.hears(vec![setting.clone(), json!({"k":"turn"})]).await;
    let old = room.seen().await;
    let link = room.chat.canvas_link().await.expect("a link");
    let mut next = hello("claude", "second");
    next.extend([setting, json!({"k":"turn"})]);
    assert!(room.relink("two", next).await);
    let next = room.seen().await;
    assert_ne!(next.destination, old.destination);
    for late in [stop(&old), hand_off(&old), set(&old), settings(&next)] {
        send(&room.sam, &late).await;
    }
    assert_eq!(room.commands().await, [json!({"do":"settings"})]);
    room.chat
        .canvas_files(link, vec![("/old/plan.md".into(), "plan.md".into())])
        .await;
    let shown = room.seen().await;
    assert!(shown.queued.is_empty() && shown.items.is_empty());
    assert_eq!(shown.settings[0].value, "ask");

    let end = || {
        vec![
            json!({"k":"turnEnd","reason":"answer"}),
            json!({"k":"turn"}),
        ]
    };
    room.hears(end()).await;
    send(&room.sam, &stop(&next)).await;
    send(&room.sam, &settings(&next)).await;
    assert_eq!(
        room.commands().await,
        [json!({"do":"settings"})],
        "the turn it saw is over"
    );
    let now = room.seen().await;
    room.hears(vec![json!({"k":"text","block":0,"text":"Writing"})])
        .await;
    send(&room.sam, &stop(&now)).await;
    assert_eq!(room.commands().await, [json!({"do":"stop"})]);
    send(&room.sam, &stop(&now)).await;
    room.says("").await;
    room.hears(end()).await;
    for wanted in [settings(&now), hand_off(&now)] {
        send(&room.sam, &wanted).await;
    }
    assert_eq!(
        room.commands().await,
        [json!({"do":"settings"})],
        "nobody collected the stop"
    );
    room.says("").await;
    assert!(room.seen().await.queued[0].handoff.is_some());
}

#[tokio::test]
async fn a_message_for_an_earlier_conversation_does_not_go_to_the_next_one() {
    let folder = tempfile::tempdir().unwrap();
    let files = kodosi_os::fs::canonicalize(folder.path())
        .unwrap()
        .join("kept");
    let mut room = Room::keeping("copilot", Some(files), None).await;
    let old = room.seen().await.destination;
    let taken = message(&old, "taken", "For Copilot");
    assert_eq!(room.sends(&taken).await, None);

    assert!(room.relink("two", hello("copilot", "first")).await);
    let same = room.seen().await;
    assert_ne!(same.destination, old);
    assert_eq!(
        room.sends(&message(&same.destination, "taken", "For Copilot"))
            .await,
        None
    );
    assert_eq!(
        room.seen().await.queued,
        same.queued,
        "the same conversation knows it"
    );

    assert!(room.relink("three", hello("claude", "second")).await);
    (room.link, room.batch) = ("two", 1);
    assert!(
        !room.hears(hello("copilot", "first")).await,
        "a late greeting"
    );
    room.link = "three";
    let new = room.seen().await.destination;
    assert!(
        room.sends(&with_file(message(&old, "late", "With a file")))
            .await
            .is_some()
    );
    assert_eq!(room.sends(&taken).await, None, "it was taken once");
    assert!(
        room.sends(&message(&new, "taken", "For Copilot"))
            .await
            .is_some()
    );
    room.says("For Claude").await;
    assert_eq!(
        room.commands().await,
        [json!({"do":"prompt","n":1,"text":"For Claude"})]
    );
    let queued = room.seen().await.queued;
    let shown = queued
        .iter()
        .map(|q| (q.text.as_str(), q.refused.is_some(), q.given.is_some()));
    assert_eq!(
        shown.collect::<Vec<_>>(),
        [
            ("For Copilot", true, false),
            ("With a file", true, false),
            ("For Claude", false, true)
        ],
        "the person still sees what did not go out"
    );
    assert_eq!(queued[1].files.len(), 1);

    send(
        &room.sam,
        &ChatRequest::Unqueue {
            id: queued[0].id.clone(),
        },
    )
    .await;
    room.says("One more").await;
    assert_eq!(
        room.commands().await,
        [json!({"do":"prompt","n":2,"text":"One more"})]
    );
    assert_eq!(room.seen().await.queued.len(), 3);
}

#[tokio::test]
async fn an_answer_goes_once_to_the_question_that_the_person_saw() {
    let mut room = Room::of("claude").await;
    let ask = |ask: &str| json!({"k":"ask","ask":ask,"tool":"Bash","input":{"command":"date"}});
    let answer = |ask: &ChatAsk, answer| ChatRequest::Answer {
        ask: ask.id.clone(),
        answer,
    };
    let mut batch = hello("claude", "first");
    batch.push(ask("a"));
    assert!(room.relink("stale", batch.clone()).await);
    let stale = room.seen().await.asks.remove(0);
    batch.push(ask("b"));
    assert!(room.relink("current", batch).await);
    let asks = room.seen().await.asks;
    assert_ne!(stale.id, asks[0].id, "the agent uses the same name again");
    let mut first = room.decision("current", "a").await;
    let mut second = room.decision("current", "b").await;

    room.reads().await;
    send(&room.sam, &answer(&stale, ChatAnswer::Allow)).await;
    send(
        &room.sam,
        &answer(&asks[0], ChatAnswer::Answers { answers: vec![] }),
    )
    .await;
    assert_eq!(
        frame(&mut room.sam).await,
        ChatFrame::AnswerRejected(asks[0].id.clone())
    );
    assert_eq!(room.seen().await.asks, asks);
    assert!(first.try_recv().is_err() && second.try_recv().is_err());

    room.hears(vec![json!({"k":"releaseAsk","ask":"a"})]).await;
    assert!(first.await.is_err());
    assert_eq!(room.seen().await.asks, asks[1..]);
    drop(second);
    send(&room.sam, &answer(&asks[0], ChatAnswer::Allow)).await;
    send(&room.sam, &answer(&asks[1], ChatAnswer::Allow)).await;
    room.says("").await;
    let hears = |decision: Result<Value, _>| Some(decision.ok()?["behavior"] == "allow");
    assert_eq!(hears(room.decision("stale", "b").await.await), None);
    assert_eq!(hears(room.decision("current", "a").await.await), None);
    assert_eq!(hears(room.decision("current", "b").await.await), Some(true));
    assert_eq!(
        hears(room.decision("current", "b").await.await),
        None,
        "it hears it once"
    );
}

#[tokio::test]
async fn a_message_that_the_chat_cannot_take_is_refused_and_leaves_no_file() {
    let folder = tempfile::tempdir().unwrap();
    let kept = kodosi_os::fs::canonicalize(folder.path())
        .unwrap()
        .join("files");
    let mut room = Room::keeping("copilot", Some(kept.clone()), None).await;
    let destination = room.seen().await.destination;
    let command = with_file(message(&destination, "m", "/compact"));
    assert!(
        room.sends(&command).await.is_some(),
        "a command takes no file"
    );
    assert!(!kept.exists());
    for (n, text) in ["/plan read it", "/tmp/example.txt"]
        .into_iter()
        .enumerate()
    {
        let message = with_file(message(&destination, &n.to_string(), text));
        assert_eq!(room.sends(&message).await, None, "{text}");
        let sent = room.commands().await;
        let words = sent[0]["text"].as_str().unwrap();
        let (_, path) = words.split_once("The person sent a file: ").unwrap();
        assert_eq!(std::fs::read(path).unwrap(), b"abc");
        room.hears(vec![
            json!({"k":"event","type":"user.message","data":{"content":words}}),
            json!({"k":"event","type":"session.idle"}),
        ])
        .await;
    }
    std::fs::remove_dir_all(&kept).unwrap();
    for _ in 0..MOST_QUEUED {
        room.says("Later").await;
    }
    let late = with_file(message(&destination, "late", "What is on it?"));
    assert!(room.sends(&late).await.is_some(), "no room");
    assert!(!kept.exists());

    let mut room = Room::of("copilot").await;
    let destination = room.seen().await.destination;
    let too_long = message(&destination, "m", &"x".repeat(MOST_MESSAGE + 1));
    assert!(room.sends(&too_long).await.is_some());
    let file = with_file(message(&destination, "m", "See the file"));
    assert!(
        room.sends(&file).await.is_some(),
        "nowhere to keep the file"
    );
    assert_eq!(
        room.sends(&message(&destination, "m", "Corrected")).await,
        None
    );
    assert_eq!(room.seen().await.queued[0].text, "Corrected");
}

#[tokio::test]
async fn resending_any_subset_after_reconnecting_never_duplicates_or_reorders_messages() {
    let words = ["first", "second", "first"];
    for retries in 0..1 << words.len() {
        let mut room = Room::of("claude").await;
        let destination = room.seen().await.destination;
        for (n, text) in words.iter().enumerate() {
            assert_eq!(
                room.sends(&message(&destination, &n.to_string(), text))
                    .await,
                None
            );
        }
        room.sam = room.chat.attach(Some(sam())).await.unwrap();
        for n in (0..words.len()).rev().filter(|n| retries & (1 << n) != 0) {
            assert_eq!(
                room.sends(&message(&destination, &n.to_string(), words[n]))
                    .await,
                None
            );
        }
        room.says("last").await;
        let queued = room.seen().await.queued;
        let queued = queued.iter().map(|queued| queued.text.as_str());
        assert_eq!(
            queued.collect::<Vec<_>>(),
            ["first", "second", "first", "last"]
        );
    }
}

#[tokio::test]
async fn a_message_whose_receipt_nobody_can_read_does_not_go_out() {
    let mut room = Room::of("claude").await;
    let destination = room.seen().await.destination;
    room.sam.receiver.close();
    send(&room.sam, &message(&destination, "unread", "Please wait")).await;
    let gone = tokio::time::timeout(Duration::from_secs(5), room.sam.sender.closed());
    gone.await
        .expect("the pipe ends, so the app opens another one");
    assert!(room.seen().await.queued.is_empty());
}

#[tokio::test]
async fn a_long_message_goes_whole_as_words_or_as_a_file_or_not_at_all() {
    let folder = tempfile::tempdir().unwrap();
    let folder = kodosi_os::fs::canonicalize(folder.path()).unwrap();
    let mut room = Room::keeping("copilot", Some(folder.join("files")), None).await;
    let words = "A line\n".repeat(MOST_MESSAGE / 7);
    room.says(&words).await;
    assert_eq!(room.commands().await[0]["text"], words.trim());
    assert!(!folder.join("files").exists());

    for line in ["frame line 0x104e0c000\n", "🌍"] {
        let body = format!("crash report\n{}\nclosing note", line.repeat(20_000));
        let mut room = Room::keeping("copilot", Some(folder.join("files")), None).await;
        room.says(&body).await;
        let sent = room.commands().await;
        let text = sent[0]["text"].as_str().unwrap();
        let (shown, path) = text
            .split_once("\n\n[Kodosi] The person sent a file: ")
            .unwrap();
        let (start, end) = shown.split_once("\n…\n").expect("both ends");
        assert!(body.starts_with(start) && body.ends_with(end) && shown.len() < 1400);
        assert_eq!(std::fs::read_to_string(path).unwrap(), body);
    }

    let file = folder.join("no folder");
    std::fs::write(&file, "").unwrap();
    let mut room = Room::keeping("copilot", Some(file), None).await;
    let destination = room.seen().await.destination;
    let words = "a".repeat(MOST_MESSAGE);
    let too_long = message(&destination, "m", &format!("{words}b"));
    assert!(room.sends(&too_long).await.is_some());
    assert_eq!(room.sends(&message(&destination, "m", &words)).await, None);
    assert_eq!(room.commands().await[0]["text"], words);
}
