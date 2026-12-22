use serde_json::{Value, json};

use super::{
    agent::{Agent, Stop},
    antigravity::Antigravity,
    claude::Claude,
    codex::Codex,
    copilot::Copilot,
    room::{ChatHandle, Job},
    state::Chat,
    *,
};

macro_rules! fixture {
    ($agent:literal, $name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/chat/fixtures/",
            $agent,
            "/",
            $name,
            ".jsonl"
        ))
    };
}

macro_rules! record {
    ($name:literal) => {
        fixture!("claude", $name)
    };
}

macro_rules! codex {
    ($name:literal) => {
        fixture!("codex", $name)
    };
}

macro_rules! copilot {
    ($name:literal) => {
        fixture!("copilot", $name)
    };
}

macro_rules! antigravity {
    ($name:literal) => {
        fixture!("antigravity", $name)
    };
}

mod antigravity;
mod claude;
mod codex;
mod copilot;
mod form;
mod room;

struct Play {
    chat: Chat,
    agent: Box<dyn Agent>,
    view: ChatSnapshot,
    changes: Vec<ChatChange>,
    calls: Vec<Value>,
    answers_by: Option<ChatPerson>,
}

impl Default for Play {
    fn default() -> Self {
        let mut play = Self::new(Box::new(Claude::default()));
        play.take(&json!({"k": "cwd", "cwd": "/home/sam/shop"}));
        play
    }
}

impl Play {
    fn new(agent: Box<dyn Agent>) -> Self {
        Self::at_home(agent, "/home/sam")
    }

    fn at_home(agent: Box<dyn Agent>, home: &str) -> Self {
        let mut chat = Chat::at_home(Some(home.to_owned()));
        Self {
            view: chat.snapshot(),
            chat,
            agent,
            changes: Vec::new(),
            calls: Vec::new(),
            answers_by: None,
        }
    }

    fn codex(records: &[&str], answers: &[ChatAnswer]) -> Self {
        let mut play = Self::new(Box::new(Codex::default()));
        play.answers_by = Some(sam());
        play.more(codex!("start"), &[]);
        let records = records.join("");
        play.more(&records, answers);
        play
    }

    fn antigravity(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::at_home(Box::new(Antigravity::default()), "/home/ana");
        play.answers_by = Some(sam());
        play.more(record, answers);
        play
    }

    fn copilot(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::new(Box::new(Copilot::default()));
        play.more(copilot!("start"), &[]);
        play.more(record, answers);
        play
    }

    fn of(record: &str, answers: &[ChatAnswer]) -> Self {
        let mut play = Self::default();
        play.more(record, answers);
        play
    }

    fn more(&mut self, record: &str, answers: &[ChatAnswer]) {
        self.agent.back(&mut self.chat);
        let mut answers = answers.iter();
        for line in record.lines() {
            let line: Value = serde_json::from_str(line).expect("a line of the record");
            if let Some(text) = line.get("prompt").and_then(Value::as_str) {
                self.chat
                    .queue(text.to_owned(), self.answers_by.clone(), Vec::new());
            }
            if line.get("stop").is_some() {
                self.stop();
            }
            match line.get("answer") {
                Some(recorded) => {
                    let ask = recorded["ask"].as_str().expect("the question");
                    let answer = answers.next().expect("an answer for each question");
                    let decision = self
                        .agent
                        .decision(&mut self.chat, ask, answer, self.answers_by.as_ref())
                        .expect("a decision");
                    assert_eq!(decision, recorded["decision"]);
                    self.agent.answered(&mut self.chat, ask, &decision);
                }
                None if line.get("k").is_some() => self.take(&line),
                None => {}
            }
            if matches!(self.agent.name(), Codex::NAME | Antigravity::NAME) {
                let calls = self.agent.commands(&mut self.chat);
                self.calls.extend(calls);
            }
            self.follow();
        }
        assert!(answers.next().is_none(), "an answer had no question");
    }

    fn stop(&mut self) {
        match self.agent.stop(&mut self.chat) {
            Stop::Command(command) => self.calls.push(command),
            Stop::Decisions(decisions) => {
                for (ask, decision) in decisions {
                    self.agent.answered(&mut self.chat, &ask, &decision);
                }
                self.calls.extend(self.agent.commands(&mut self.chat));
            }
            Stop::Nothing => {}
        }
    }

    fn take(&mut self, event: &Value) {
        self.agent.apply(&mut self.chat, event);
        self.follow();
    }

    fn follow(&mut self) {
        let Some(update) = self.chat.take() else {
            return;
        };
        self.replay(&update);
        assert_eq!(
            self.view,
            self.chat.snapshot(),
            "the viewer has another chat"
        );
        self.changes.extend(update.changes);
    }

    fn replay(&mut self, update: &ChatUpdate) {
        assert_eq!(update.revision, self.view.revision + 1);
        self.view.revision = update.revision;
        for change in &update.changes {
            match change {
                ChatChange::Insert { index, items } => {
                    let index = *index as usize;
                    self.view.items.splice(index..index, items.iter().cloned());
                }
                ChatChange::Item { item } => {
                    match self.view.items.iter_mut().find(|known| known.id == item.id) {
                        Some(known) => *known = item.clone(),
                        None => self.view.items.push(item.clone()),
                    }
                }
                ChatChange::Text { id, text: more } => {
                    let item = self.view.items.iter_mut().find(|item| &item.id == id);
                    let Some(ChatBody::Text { text, .. } | ChatBody::Reasoning { text, .. }) =
                        item.map(|item| &mut item.body)
                    else {
                        panic!("more text for a non-text item");
                    };
                    text.push_str(more);
                }
                ChatChange::ToolText {
                    id,
                    text: more,
                    clip,
                } => {
                    let item = self
                        .view
                        .items
                        .iter_mut()
                        .find(|item| &item.id == id)
                        .unwrap();
                    let ChatBody::Tool { tool } = &mut item.body else {
                        panic!("missing tool");
                    };
                    let Some(ToolDetail::Plan { text } | ToolDetail::Command { output: text, .. }) =
                        &mut tool.detail
                    else {
                        panic!("unexpected tool detail");
                    };
                    text.push_str(more);
                    if let Some(clip) = clip {
                        let units = text.encode_utf16().collect::<Vec<_>>();
                        let start = String::from_utf16(&units[..clip.head as usize]).unwrap();
                        let end =
                            String::from_utf16(&units[units.len() - clip.tail as usize..]).unwrap();
                        *text = start + &clip.separator + &end;
                    }
                }
                ChatChange::Remove { id } => self.view.items.retain(|item| &item.id != id),
                ChatChange::Asks { asks } => self.view.asks.clone_from(asks),
                ChatChange::Queued { queued } => self.view.queued.clone_from(queued),
                ChatChange::Tasks { tasks } => self.view.tasks.clone_from(tasks),
                ChatChange::Helpers { helpers } => self.view.helpers.clone_from(helpers),
                ChatChange::Commands { commands } => self.view.commands.clone_from(commands),
                ChatChange::Settings { settings } => self.view.settings.clone_from(settings),
                ChatChange::Peers { peers } => self.view.peers.clone_from(peers),
                ChatChange::Facts { facts } => self.view.facts = (**facts).clone(),
                ChatChange::State { state, now } => {
                    self.view.state = *state;
                    self.view.now.clone_from(now);
                }
                ChatChange::Reset { destination } => {
                    self.view.destination.clone_from(destination);
                    self.view.items.clear();
                    self.view.rows.clear();
                    self.view.asks.clear();
                    self.view.tasks.clear();
                    self.view.helpers.clear();
                }
            }
        }
        if let Some(outline) = &update.outline {
            self.view.rows.truncate(outline.from as usize);
            self.view.rows.extend_from_slice(&outline.rows);
        }
    }

    fn tools(&self) -> Vec<&ChatTool> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Tool { tool } => Some(&**tool),
                _ => None,
            })
            .collect()
    }

    fn people(&self) -> Vec<&str> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Person { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn answers(&self) -> Vec<&str> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn ends(&self) -> Vec<TurnEnd> {
        self.view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Turn { end, .. } => Some(*end),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn the_reply_replay_matches_the_reconnected_transcript() {
    let mut frames = include_str!("../fixtures/clients/replies.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<ChatFrame>(line).unwrap());
    let Some(ChatFrame::Snapshot(start)) = frames.next() else {
        panic!("the replay needs an opening snapshot")
    };
    let mut play = Play::new(Box::new(Codex::default()));
    play.view = *start;
    assert_eq!(
        play.view.rows,
        rows::rows(&play.view.items, play.view.state)
    );
    let mut reconnected = false;
    for frame in frames {
        match frame {
            ChatFrame::Update(update) => play.replay(&update),
            ChatFrame::Snapshot(view) if !reconnected => {
                assert_eq!(play.view, *view);
                reconnected = true;
            }
            ChatFrame::Snapshot(view) => play.view = *view,
            _ => panic!("expected a transcript frame"),
        }
        assert_eq!(
            play.view.rows,
            rows::rows(&play.view.items, play.view.state)
        );
    }
    assert!(reconnected);
}

fn line(sign: ChangeSign, text: &str) -> ChangeLine {
    ChangeLine {
        sign,
        text: text.to_owned(),
    }
}

fn events(record: &str) -> Vec<Value> {
    record
        .lines()
        .map(|line| serde_json::from_str(line).expect("a line of the record"))
        .collect()
}

fn codex_note(play: &mut Play, method: &str, mut params: Value) {
    params["threadId"] = json!(play.agent.conversation().expect("the root thread"));
    play.take(&json!({"k":"note","m":method,"p":params}));
}

#[test]
fn command_approvals_keep_every_line_of_the_requested_action() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut request = events(antigravity!("allow"))
        .into_iter()
        .find(|e| e["k"] == "request")
        .unwrap();
    for command in [
        "pwd\ndate\nls\nprintf final".to_owned(),
        format!("printf '{}終'\nprintf final", "x".repeat(MOST_TARGET)),
    ] {
        let mut acp = Play::antigravity(&before, &[]);
        request["p"]["toolCall"]["rawInput"]["CommandLine"] = json!(command);
        acp.take(&request);
        let mut copilot = Play::copilot("", &[]);
        copilot.take(&json!({"k":"event","type":"tool.execution_start","data":{
            "toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}
        }}));
        copilot.take(&json!({"k":"ask","ask":"once","request":{
            "kind":"shell","toolCallId":"a","fullCommandText":command
        }}));
        for play in [acp, copilot] {
            let AskBody::Permission { tool, .. } = &play.view.asks[0].body else {
                panic!("expected a permission")
            };
            assert!(
                matches!(&tool.detail, Some(ToolDetail::Command { command: shown, .. }) if shown == &command)
            );
        }
    }
}

#[test]
fn a_clipped_command_cannot_be_approved_in_chat() {
    let command = format!("{}💬", "x".repeat(MOST_OUTPUT - 1));
    let mut claude = Play::default();
    claude.take(&json!({"k":"ask","ask":"a","tool":"Bash","input":{"command":command}}));
    assert!(claude.view.asks.is_empty());

    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut acp = Play::antigravity(&before, &[]);
    let mut request = events(antigravity!("allow"))
        .into_iter()
        .find(|e| e["k"] == "request")
        .unwrap();
    request["p"]["toolCall"]["rawInput"]["CommandLine"] = json!(command);
    acp.take(&request);
    assert!(acp.view.asks.is_empty());
}

fn open_thread(play: &mut Play, id: &str) {
    play.take(&json!({
        "k":"note", "m":"thread/started", "p":{"thread":{"id":id,"ephemeral":false}}
    }));
}

#[test]
fn mixed_patches_report_only_image_files_without_losing_the_full_step() {
    let mut play = Play::copilot("", &[]);
    let patch = "*** Begin Patch\n*** Update File: src/app.rs\n*** Delete File: old.jpg\n*** Add File: art/first, last.svg\n*** End Patch";
    play.take(&json!({"k":"event","type":"tool.execution_start","data":{
        "toolCallId":"patch","toolName":"apply_patch","arguments":patch
    }}));
    play.take(
        &json!({"k":"event","type":"tool.execution_complete","data":{
            "toolCallId":"patch","success":true
        }}),
    );
    assert_eq!(play.tools()[0].picture_target, "first, last.svg");
    assert!(play.tools()[0].target.contains("app.rs"));

    let mut play = Play::codex(&[], &[]);
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{
            "id":"files","type":"fileChange","status":"completed","changes":[
                {"kind":{"type":"add"},"path":"art/first, last.svg","diff":"<svg/>"},
                {"kind":{"type":"delete"},"path":"old.jpg","diff":""},
                {"kind":{"type":"update"},"path":"src/app.rs","diff":"+fn main() {}"}
            ]
        }}),
    );
    assert_eq!(play.tools()[0].picture_target, "first, last.svg");
    assert!(play.tools()[0].target.contains("app.rs"));
}

#[test]
fn heavy_tool_previews_are_bounded_without_aging_out_the_dialogue() {
    let mut chat = Chat::default();
    let first = chat.push(0, agent::person("Keep this question", None));
    let answer = chat.push(1, agent::answer("Keep the reply", false));
    let reads: Vec<_> = (0..200)
        .map(|_| {
            chat.push(
                2,
                ChatBody::Tool {
                    tool: Box::new(ChatTool::new("look", ToolKind::Read, ToolState::Done)),
                },
            )
        })
        .collect();
    let mut last = String::new();
    for _ in 0..240 {
        last = chat.push(3, agent::reasoning(&"a".repeat(MOST_TEXT), false));
        chat.take();
    }
    assert!(chat.body(&first).is_some() && chat.body(&answer).is_some());
    assert!(chat.body(&last).is_some());
    let partial = chat.snapshot();
    assert!(reads.iter().all(|id| chat.body(id).is_some()));
    assert!(partial.items.len() < 242 + reads.len());
    assert!(serde_json::to_vec(&partial).unwrap().len() < crate::canvas::MOST_PIPE_FRAME);
}

#[test]
fn a_full_live_tool_window_makes_room_for_recovered_conversation_in_order() {
    let mut play = Play::new(Box::new(Codex::default()));
    let step = || ChatBody::Tool {
        tool: Box::new(ChatTool::new("look", ToolKind::Read, ToolState::Done)),
    };
    for _ in 0..MOST_STEPS {
        play.chat.push(1, step());
    }
    play.follow();
    let end = play.view.items.last().unwrap().id.clone();
    play.changes.clear();
    play.chat.restore_history(|history| {
        history.chat.push(0, agent::person("Earlier", None));
        history.chat.push(0, step());
        history.after(&end);
        history.chat.push(2, agent::answer("Later", false));
    });
    play.follow();
    assert_eq!(play.people(), ["Earlier"]);
    assert_eq!(play.answers(), ["Later"]);
    assert_eq!(play.tools().len(), MOST_STEPS);
    assert_eq!(play.view.items[play.view.items.len() - 2].id, end);
    assert!(!play.changes.iter().any(|change| matches!(change,
        ChatChange::Insert { items, .. } if items.iter().any(|item| matches!(item.body, ChatBody::Tool { .. }))
    )));
}

#[test]
fn trimming_a_replay_gap_keeps_both_sides_of_the_live_message_in_order() {
    let mut play = Play::new(Box::new(Codex::default()));
    let step = || ChatBody::Tool {
        tool: Box::new(ChatTool::new("look", ToolKind::Read, ToolState::Done)),
    };
    let live = play.chat.push(1, agent::answer("Live", false));
    play.follow();
    play.chat.restore_history(|history| {
        history.chat.push(0, agent::answer("First", false));
        let source = history.chat.push(0, step());
        history.chat.set_sources(
            &source,
            0,
            vec![ChatSource {
                label: "Reference".into(),
                url: "https://example.org".into(),
            }],
        );
        history.after(&live);
        history.chat.push(2, agent::answer("Next", false));
        for _ in 0..MOST_STEPS {
            history.chat.push(3, step());
        }
    });
    play.follow();
    assert_eq!(play.answers(), ["First", "Live", "Next"]);
    assert!(
        !play
            .view
            .items
            .iter()
            .any(|item| matches!(item.body, ChatBody::Sources { .. }))
    );
}

#[test]
fn a_recovered_message_and_its_references_stay_together_at_the_history_boundary() {
    let mut chat = state::Chat::default();
    let live: Vec<String> = (0..MOST_DIALOGUE)
        .map(|n| {
            chat.push(
                n as u64,
                ChatBody::Text {
                    text: format!("live-{n}"),
                    live: false,
                },
            )
        })
        .collect();
    chat.restore_history(|history| {
        history.after(&live[0]);
        let missed = history.chat.push(
            1,
            ChatBody::Text {
                text: "missed".to_owned(),
                live: false,
            },
        );
        history.chat.set_sources(
            &missed,
            1,
            vec![ChatSource {
                label: "src".to_owned(),
                url: "https://example.org".to_owned(),
            }],
        );
    });
    assert!(matches!(&chat.items()[0].body, ChatBody::Text { text, .. } if text == "missed"));
    assert!(matches!(&chat.items()[1].body, ChatBody::Sources { .. }));
    chat.push(2, agent::answer("one more", false));
    assert_eq!(chat.items().len(), MOST_DIALOGUE);
    assert_eq!(chat.items()[0].id, live[1]);
}

async fn report(chat: &ChatHandle, link: &str, batch: u64, events: Vec<Value>) -> bool {
    let (reply, heard) = tokio::sync::oneshot::channel();
    let job = Job::Events {
        link: link.to_owned(),
        batch,
        events,
        process_session: None,
        reply,
    };
    chat.jobs()
        .upgrade()
        .expect("the chat")
        .send(job)
        .await
        .ok();
    heard.await.expect("the chat answers")
}

async fn frame(ends: &mut crate::canvas::PipeEnds) -> ChatFrame {
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), ends.receiver.recv())
        .await
        .expect("a frame in time")
        .expect("the pipe is open");
    serde_json::from_slice(&frame).expect("a frame of the chat")
}

#[tokio::test]
async fn canvas_results_preserve_exact_file_and_conversation_identity() {
    let chat = ChatHandle::spawn("canvas".into(), None, None, None);
    let hello = || vec![json!({"k":"hello","agent":"copilot"})];
    assert!(report(&chat, "one", 1, hello()).await);
    let previous = chat.canvas_link().await.unwrap();
    assert!(report(&chat, "one", 2, hello()).await);
    let current = chat.canvas_link().await.unwrap();
    chat.canvas_files(previous, vec![("/old/file.md".into(), "file.md".into())])
        .await;
    for key in ["/a/file.md", "/a/file.md", "/b/file.md"] {
        chat.canvas_files(current, vec![(key.into(), "file.md".into())])
            .await;
    }
    let mut viewer = chat.attach("me".into(), "Me".into()).await.unwrap();
    let ChatFrame::Snapshot(snapshot) = frame(&mut viewer).await else {
        panic!("expected snapshot")
    };
    let keys: Vec<_> = snapshot
        .items
        .iter()
        .filter_map(|item| match &item.body {
            ChatBody::CanvasFile { key, .. } => Some(key.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(keys, ["/a/file.md", "/b/file.md"]);
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_session_s_own_program_names_the_conversation_that_its_app_shows() {
    let chat = ChatHandle::spawn(String::new(), None, None, None);
    let jobs = chat.jobs().upgrade().expect("the chat");
    let shown = |process_session| Job::AppShows {
        conversation: Some("c0ffee00-1111-4222-8333-444455556666".to_owned()),
        process_session: Some(process_session),
    };
    jobs.send(Job::Terminal {
        process_session: 40,
    })
    .await
    .ok();
    jobs.send(shown(41)).await.ok();
    assert_eq!(
        chat.app_conversation().await,
        None,
        "a program that left the session's terminal names none"
    );
    jobs.send(shown(40)).await.ok();
    assert_eq!(
        chat.app_conversation().await.as_deref(),
        Some("c0ffee00-1111-4222-8333-444455556666")
    );
    assert_eq!(
        chat.conversation().await,
        None,
        "another agent's restore never takes the app's conversation"
    );
}

fn sam() -> ChatPerson {
    ChatPerson {
        id: "sam".to_owned(),
        name: "Sam".to_owned(),
    }
}

fn calls<'a>(play: &'a Play, method: &str) -> Vec<&'a Value> {
    play.calls
        .iter()
        .filter(|call| call["m"] == method)
        .collect()
}

#[test]
fn chat_previews_show_the_actual_edit_inside_a_long_file() {
    let before = "same line\r\n".repeat(10_000);
    let after = "end\n".repeat(10_000);
    let change = diff::between(
        &format!("{before}old\n{after}"),
        &format!("{before}new\n{after}"),
    );
    assert_eq!((change.added, change.removed), (1, 1));
    assert!(change.lines.contains(&line(ChangeSign::Removed, "old")));
    assert!(change.lines.contains(&line(ChangeSign::Added, "new")));
    let large = "new line\n".repeat(100_000);
    let all = diff::written(&large);
    assert_eq!(
        (all.added, all.removed, all.lines.len()),
        (100_000, 0, MOST_LINES)
    );
    let erased = diff::between(&large, "");
    assert_eq!(
        (erased.added, erased.removed, erased.lines.len()),
        (0, 100_000, MOST_LINES)
    );
}

#[test]
fn chat_previews_keep_utf8_boundaries_line_endings_and_both_sides_of_a_rewrite() {
    for (left, right) in [("é", "è"), ("é", "ĩ"), ("💨", "💧"), ("", "🙂")] {
        let before = format!("{}{}\r\n{}", "same\n".repeat(12), left, "tail\n".repeat(21));
        let after = format!(
            "{}{}\r\n{}",
            "same\n".repeat(12),
            right,
            "tail\n".repeat(21)
        );
        let change = diff::between(&before, &after);
        assert_eq!((change.added, change.removed), (1, 1));
        assert!(change.lines.contains(&line(ChangeSign::Removed, left)));
        assert!(change.lines.contains(&line(ChangeSign::Added, right)));
    }
    let large = diff::between(&"α\n".repeat(5000), &"β\n".repeat(5100));
    assert_eq!(
        (large.added, large.removed, large.lines.len()),
        (5100, 5000, MOST_LINES)
    );
    assert_eq!(large.lines[0].sign, ChangeSign::Removed);
    assert_eq!(large.lines.last().unwrap().sign, ChangeSign::Added);
}

async fn linked(chat: &SessionChat) {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        chat.handle.linked().wait_for(Option::is_some),
    )
    .await
    .expect("the chat follows the agent in time")
    .expect("the chat is there");
}

fn address<'a>(chat: &'a SessionChat, variable: &str) -> Option<&'a str> {
    chat.variables
        .iter()
        .find(|(name, _)| *name == variable)
        .map(|(_, address)| address.as_str())
}

fn split_at(record: &str, mark: &str) -> (String, String) {
    let at = record
        .lines()
        .position(|line| line.contains(mark))
        .expect("the mark");
    let lines = record.lines().collect::<Vec<_>>();
    (lines[..at].join("\n"), lines[at..].join("\n"))
}

#[test]
fn activity_counts_only_visible_running_tools() {
    let mut chat = Chat::default();
    let helper = || ChatBody::Tool {
        tool: Box::new(ChatTool::new("worker", ToolKind::Agent, ToolState::Running)),
    };
    assert_eq!(chat.activity().helper_count(), 0);
    let first = chat.push(0, helper());
    assert_eq!(chat.activity().helper_count(), 1);
    chat.change_tool(&first, |tool| tool.state = ToolState::Done);
    assert_eq!(chat.activity().helper_count(), 0);
    chat.put(&first, helper());
    assert_eq!(chat.activity().helper_count(), 1);
    chat.remove(&first);
    assert_eq!(chat.activity().helper_count(), 0);
    chat.push(0, helper());
    for _ in 0..MOST_STEPS {
        chat.push(0, agent::reasoning("finished", false));
    }
    assert_eq!(chat.activity().helper_count(), 1);
    chat.reset();
    assert_eq!(chat.activity().helper_count(), 0);
}

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

async fn send(viewer: &crate::canvas::PipeEnds, request: &ChatRequest) {
    let request = serde_json::to_vec(request).expect("a request");
    viewer.sender.send(request).await.expect("the pipe is open");
}

async fn commands_for(chat: &ChatHandle, link: &str) -> Vec<Value> {
    let (reply, next) = tokio::sync::oneshot::channel();
    chat.jobs()
        .upgrade()
        .unwrap()
        .send(Job::Next {
            link: link.into(),
            reply,
        })
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), next)
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

async fn accepted(viewer: &mut crate::canvas::PipeEnds, request: &ChatRequest) {
    send(viewer, request).await;
    loop {
        if let ChatFrame::Sent { refusal, .. } = frame(viewer).await {
            assert!(refusal.is_none(), "{refusal:?}");
            return;
        }
    }
}

async fn snapshot(chat: &ChatHandle) -> Box<ChatSnapshot> {
    let mut viewer = chat.attach("other".into(), "Other".into()).await.unwrap();
    initial(&mut viewer).await
}

async fn initial(viewer: &mut crate::canvas::PipeEnds) -> Box<ChatSnapshot> {
    let ChatFrame::Snapshot(snapshot) = frame(viewer).await else {
        panic!("snapshot")
    };
    snapshot
}

#[test]
fn full_approval_lists_keep_the_first_question_and_leave_excess_requests_to_the_provider() {
    let (antigravity, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let (copilot, _) = split_at(copilot!("always"), "\"k\":\"ask\"");
    let (codex, _) = split_at(codex!("session"), "\"k\":\"request\"");
    for (mut play, record, key) in [
        (Play::default(), record!("always"), "ask"),
        (Play::copilot(&copilot, &[]), copilot!("always"), "ask"),
        (Play::codex(&[&codex], &[]), codex!("session"), "id"),
        (
            Play::antigravity(&antigravity, &[]),
            antigravity!("allow"),
            "id",
        ),
    ] {
        let mut request = events(record)
            .into_iter()
            .find(|event| matches!(event["k"].as_str(), Some("ask" | "request")))
            .unwrap();
        for n in 0..MOST_ASKS {
            request[key] = json!(n.to_string());
            play.take(&request);
        }
        assert_eq!(play.view.asks.len(), MOST_ASKS, "{}", play.agent.name());
        let before = play.view.asks.clone();
        request[key] = json!("overflow");
        play.take(&request);
        assert!(play.view.asks == before, "{}", play.agent.name());
        let first = play
            .chat
            .provider_ask(&before[0].id, &ChatAnswer::Allow)
            .unwrap()
            .to_owned();
        let decision = play
            .agent
            .decision(&mut play.chat, &first, &ChatAnswer::Allow, None)
            .unwrap();
        assert!(play.agent.answered(&mut play.chat, &first, &decision));
        play.take(&request);
        assert_eq!(play.view.asks.len(), MOST_ASKS);
        assert_ne!(play.view.asks.last().unwrap().id, before.last().unwrap().id);
    }
}

async fn wait_for_ask(
    chat: &ChatHandle,
    link: &str,
    ask: &str,
) -> tokio::sync::oneshot::Receiver<super::room::Asked> {
    let (reply, asked) = tokio::sync::oneshot::channel();
    chat.jobs()
        .upgrade()
        .unwrap()
        .send(Job::Ask {
            link: link.into(),
            ask: ask.into(),
            reply,
        })
        .await
        .unwrap();
    asked
}

fn message(destination: &str, id: &str, text: &str) -> ChatRequest {
    ChatRequest::Send {
        destination: destination.to_owned(),
        id: id.to_owned(),
        text: text.to_owned(),
        prompt_for: None,
        literal: false,
        pictures: Vec::new(),
        files: Vec::new(),
    }
}

#[test]
fn streamed_previews_match_every_snapshot_across_unicode_cuts_and_large_bursts() {
    for batch in [1, 2, 7, 31] {
        let mut play = Play::codex(&[], &[]);
        let thread = play.agent.conversation().unwrap();
        let start = json!({"k":"note","m":"item/started","p":{"threadId":thread,
            "item":{"type":"commandExecution","id":"job","command":"list","status":"inProgress"}}});
        play.agent.apply(&mut play.chat, &start);
        let id = play.chat.items().last().unwrap().id.clone();
        let mut expected = String::new();
        let fragments = [
            "a".repeat(2453),
            "🙂".repeat(411),
            "x".into(),
            "α".into(),
            "y".into(),
            "🧑‍💻".repeat(18),
            "e\u{301}".repeat(9),
            "x".repeat(17),
            "\n".into(),
            "語".repeat(12),
        ];
        for (i, more) in fragments
            .iter()
            .cycle()
            .take(250)
            .chain([&"☔".repeat(3000)])
            .enumerate()
        {
            expected = state::ends_of(&(expected + more), MOST_OUTPUT);
            play.chat.write_tool(&id, ToolKind::Command, more);
            if i >= batch {
                assert!(play.chat.only_grew());
            }
            assert!(
                matches!(&play.chat.tool(&id).unwrap().detail,Some(ToolDetail::Command {output,..}) if output == &expected)
            );
            if (i + 1) % batch == 0 {
                play.follow();
            }
        }
        play.follow();
        play.chat.write_tool(&id, ToolKind::Command, "discard");
        if batch % 2 == 0 {
            play.chat.reset();
        } else {
            play.chat.remove(&id);
        }
        play.follow();
    }
}

#[test]
fn direct_relays_round_trip_quoted_session_names_and_preserve_attribution() {
    let session = "Fix: \"auth\"";
    let text = "Check \"evict_expired\" in lru.rs?";
    let id = uuid::Uuid::now_v7();
    for (sender, owner) in [("Ben", "Ben"), (relay::LOCAL_PERSON, "")] {
        let from = relay::Sender::Agent {
            person: sender.into(),
            agent: "Codex".into(),
            terminal: Some(relay::Place {
                id,
                name: session.into(),
                folder: Some("/home/ben/api".into()),
            }),
        };
        let line = relay::message_line(&from, text);
        assert!(line.contains("/home/ben/api"));
        assert!(line.contains(&format!("kodosi session message \"{id}\"")));
        let parsed = mention::Message::heard(&line, true);
        assert_eq!(parsed.words, text);
        let source = parsed.relay.unwrap();
        assert_eq!(source.person, owner);
        assert_eq!(source.agent, "codex");
        assert_eq!(source.agent_label, "Codex");
        assert_eq!(source.session, session);
        assert_eq!(source.session_id, Some(id.to_string()));
        assert!(source.project.is_empty());
        assert!(matches!(
            agent::person(&line, Some(sam())),
            ChatBody::Person {
                relay: None,
                by: Some(_),
                ..
            }
        ));
    }
}

#[test]
fn project_relays_keep_the_sender_and_earliest_unread_position() {
    let project = uuid::Uuid::now_v7();
    let post = |from, position| relay::Mention {
        author: "ana".into(),
        project: "API: v2".into(),
        project_id: project,
        from,
        text: "@Build check\r/exit\n the\u{1b}[2J te\u{202e}st".into(),
        position,
    };
    let agent = post(
        relay::Sender::Agent {
            person: "Maya".into(),
            agent: "Claude Code".into(),
            terminal: Some(relay::Place {
                id: uuid::Uuid::now_v7(),
                name: "Builder".into(),
                folder: None,
            }),
        },
        9,
    );
    let line = relay::mention_line(std::slice::from_ref(&agent)).unwrap();
    assert!(line.contains("kodosi project post"));
    assert!(line.contains(&format!("--project {project}")));
    let parsed = mention::Message::heard(&line, true);
    assert_eq!(parsed.words, "@Build check /exit the [2J test");
    let source = parsed.relay.unwrap();
    assert_eq!(source.person, "Maya");
    assert_eq!(source.agent, "claude");
    assert_eq!(source.session, "Builder");
    assert_eq!(source.project, "API: v2");

    let ana = relay::Sender::Person("Ana".into());
    let batch = relay::mention_line(&[agent, post(ana.clone(), 7), post(ana, 12)]).unwrap();
    assert!(batch.contains("kodosi project read --since 6"));
    assert!(!batch.contains(['\n', '\r']));
    let parsed = mention::Message::heard(&batch, true);
    assert!(parsed.words.is_empty());
    let source = parsed.relay.unwrap();
    assert_eq!(source.count, 3);
    assert_eq!(source.project, "API: v2");
    assert_eq!(source.person.matches("Ana").count(), 1);
    assert!(source.person.contains("Claude Code") && source.person.contains("Maya"));
}

#[test]
fn message_bodies_cannot_forge_a_relay_sender() {
    let fake = "[Kodosi] Message from Codex (agent of Ben): \"not relayed\"";
    let parsed = mention::Message::heard(fake, true);
    assert_eq!(parsed.words, fake);
    assert!(parsed.relay.is_none());

    let from = relay::Sender::Person("Ana".into());
    let text = "X (agent of Bob) in the project \"Fake\": \"Hi\"";
    let direct = relay::message_line(&from, text);
    let project = relay::mention_line(&[relay::Mention {
        author: "ana".into(),
        project: "Launch".into(),
        project_id: uuid::Uuid::now_v7(),
        from,
        text: text.into(),
        position: 1,
    }])
    .unwrap();
    for (line, expected) in [(direct, ""), (project, "Launch")] {
        let parsed = mention::Message::heard(&line, true);
        assert_eq!(parsed.words, text);
        let source = parsed.relay.unwrap();
        assert_eq!(source.person, "Ana");
        assert_eq!(source.project, expected);
        assert!(source.agent.is_empty() && source.agent_label.is_empty());
    }
}

#[test]
fn a_clipped_chat_message_fits_with_its_separator_and_keeps_both_ends() {
    let message = format!("start {} finish", "🙂".repeat(MOST_MESSAGE / 4));
    let clipped = state::ends_of(&message, MOST_MESSAGE);
    assert!(clipped.len() <= MOST_MESSAGE);
    assert!(clipped.starts_with("start ") && clipped.ends_with(" finish"));
    assert!(clipped.contains('\u{2026}'));
    assert_eq!(state::ends_of("a🙂z", 4), "a");
}

#[test]
fn transcript_truncation_preserves_opening_prompt_and_latest_tail() {
    let items = vec![ChatItem {
        id: "open".to_owned(),
        at: 0,
        body: ChatBody::Person {
            text: "Original task: fix login refresh token race.".to_owned(),
            by: None,
            handoff: None,
            relay: None,
            pictures: Vec::new(),
            files: Vec::new(),
            mentions: Vec::new(),
        },
    }];
    for symbol in ["x", "β", "界", "🟢"] {
        let mut items = items.clone();
        let filler = symbol.repeat(4096 / symbol.len());
        for i in 0..24 {
            items.push(ChatItem {
                id: format!("mid-{i}"),
                at: u64::try_from(i + 1).unwrap(),
                body: ChatBody::Text {
                    text: format!("Middle update {i}: {filler}"),
                    live: false,
                },
            });
        }
        items.push(ChatItem {
            id: "end".to_owned(),
            at: 25,
            body: ChatBody::Text {
                text: "Final result: all 14 auth tests pass.".to_owned(),
                live: false,
            },
        });
        let snapshot = ChatSnapshot {
            items,
            ..ChatSnapshot::default()
        };
        let rendered = transcript(&snapshot, &[]).expect("non-empty transcript");
        assert!(rendered.contains("Original task: fix login refresh token race."));
        assert!(rendered.contains("middle of conversation omitted"));
        assert!(rendered.contains("Final result: all 14 auth tests pass."));
        assert!(rendered.len() < 70 * 1024);
        assert!(!rendered.contains('�'));
    }
}
