//! A person with computers and a phone, a server between them, and stand-ins for the agents.

pub(super) use std::time::Duration;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

pub(super) use serde_json::json;
pub(super) use tokio::time::Instant;
pub(super) use uuid::Uuid;

use crate::agents::{AgentChoiceChange, Runner};
use crate::dosi::{
    AGENTS, Chat, DosiAgent, DosiComputer, DosiEntry, DosiLog, Output, PerFile, WorkspaceResult,
    WorkspaceWrite,
    chat::Account,
    engine::{Answer, Runners},
};
pub(super) use crate::{
    agents::Agent,
    dosi::{
        DosiBody, DosiFile, DosiItem, DosiRecord, DosiState, DosiTone, DosiVoice, SharedText,
        engine::Engine,
    },
    network,
};

const LONG: Duration = Duration::from_secs(60);
const CLAUDE: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s' "$*" | tr '\n' ' ' >> "$here/arguments"
printf '\n' >> "$here/arguments"
printf '%s' "$KODOSI_DOSI_TOKEN" > "$here/token"
session=""
resumed=no
while [ $# -gt 0 ]; do
  case "$1" in
    --session-id) session="$2"; shift ;;
    --resume) session="$2"; resumed=yes; shift ;;
  esac
  shift
done
if [ "$resumed" = yes ] && [ -e "$here/missing" ]; then
  rm "$here/missing"
  echo "No conversation found with session ID: $session" >&2
  exit 1
fi
echo "{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"$session\"}"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$here/input"
  case "$line" in
    *'"subtype":"interrupt"'*)
      echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"rejected","is_error":true}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":""}'
      ;;
    *'"content":"slow'*)
      echo '{"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"kodosi session read api"}}]}}'
      ;;
    *'"type":"user"'*)
      echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Two "}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"need you."}}}'
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Two need you."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"result":"Two need you."}'
      ;;
  esac
done
"#;

const COPILOT: &str = r#"#!/usr/bin/env python3
import json, os, sys

here = os.path.dirname(os.path.abspath(__file__))

def send(obj):
    b = json.dumps(obj).encode()
    sys.stdout.buffer.write(f"Content-Length: {len(b)}\r\n\r\n".encode() + b)
    sys.stdout.buffer.flush()

def recv():
    length = None
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        s = line.decode().strip()
        if not s:
            if length is not None:
                break
            continue
        if s.lower().startswith("content-length:"):
            length = int(s.split(":", 1)[1].strip())
    return json.loads(sys.stdin.buffer.read(length).decode())

sid = None
while True:
    msg = recv()
    if msg is None:
        break
    with open(os.path.join(here, "copilot_log"), "a") as f:
        f.write(json.dumps(msg) + "\n")
    method = msg.get("method")
    rid = msg.get("id")
    params = msg.get("params") or {}
    if method == "session.resume":
        missing = os.path.join(here, "missing")
        if os.path.exists(missing):
            os.remove(missing)
            send({"jsonrpc": "2.0", "id": rid, "error": {"code": -32603, "message": f"Session not found: {params.get('sessionId')}"}})
            continue
        sid = params.get("sessionId")
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.create":
        sid = params.get("sessionId") or "cp-created"
        send({"jsonrpc": "2.0", "id": rid, "result": {"sessionId": sid}})
    elif method == "session.send":
        if params.get("prompt") == "ambiguous" and not os.path.exists(os.path.join(here, "accepted")):
            open(os.path.join(here, "accepted"), "w").close()
            sys.exit(1)
        send({"jsonrpc": "2.0", "id": rid, "result": {"messageId": "u1"}})
        prompt = params.get("prompt", "")
        if prompt == "fail then idle":
            for kind in ["session.error", "session.idle"]:
                send({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":sid,"event":{"type":kind,"data":{"message":"provider error"}}}})
            continue
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message_delta", "data": {"messageId": "m1", "deltaContent": "Copilot: "}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "assistant.message", "data": {"messageId": "m1", "content": f"Copilot: {prompt}"}}}})
        send({"jsonrpc": "2.0", "method": "session.event", "params": {"sessionId": sid, "event": {"type": "session.idle", "data": {}}}})
"#;

struct Stub {
    agent: Agent,
    program: PathBuf,
}

impl Runners for Stub {
    fn installed(&self) -> Answer<Option<Vec<DosiAgent>>> {
        let here = self.agent;
        let known = AGENTS.map(|agent| DosiAgent {
            agent,
            installed: agent == here,
        });
        Box::pin(async move { Some(known.to_vec()) })
    }

    fn runner(&self, _: Agent, _: String) -> Answer<Result<Runner, String>> {
        let runner = Runner {
            program: self.program.clone(),
            path: std::env::var_os("PATH"),
            variables: Vec::new(),
        };
        Box::pin(async move { Ok(runner) })
    }
}

#[derive(Default)]
pub(super) struct Server {
    pub records: Vec<(Uuid, DosiRecord)>,
    pub files: PerFile<Option<SharedText>>,
    pub devices: BTreeSet<String>,
}

impl Server {
    pub(super) fn read(&self, device: Uuid, after: u64) -> DosiLog {
        if after > self.records.len() as u64 {
            return lost();
        }
        let entries = (1..)
            .zip(&self.records)
            .filter(|(sequence, _)| *sequence > after)
            .map(|(sequence, (writer, record))| DosiEntry {
                sequence,
                mine: *writer == device,
                device: writer.to_string(),
                record: record.clone(),
            })
            .collect::<Vec<_>>();
        DosiLog {
            sequence: entries.last().map_or(after, |entry| entry.sequence),
            entries,
            files: self.files.clone(),
            reset: false,
            devices: self.devices.clone(),
        }
    }

    pub(super) fn write(&mut self, device: Uuid, record: DosiRecord) -> u64 {
        self.records.push((device, record));
        self.records.len() as u64
    }

    fn save(&mut self, write: &WorkspaceWrite) -> WorkspaceResult {
        let sequence = self.records.len() as u64;
        let file = &mut self.files[write.edit.file];
        file.as_ref()
            .and_then(|current| write.check(current.text.as_deref(), sequence))
            .unwrap_or_else(|| {
                *file = Some(SharedText {
                    text: write.edit.text.clone(),
                });
                WorkspaceResult::Confirmed(sequence)
            })
    }

    /// The texts of the requests in the log.
    pub(super) fn asks(&self) -> Vec<String> {
        let records = self.records.iter();
        let asks = records.filter_map(|(_, record)| match record {
            DosiRecord::Ask { item, .. } => Some(item.clone()),
            _ => None,
        });
        people(&asks.collect::<Vec<_>>())
    }
}

#[derive(Clone, Default)]
pub(super) struct Net(Arc<Mutex<Server>>);

impl Net {
    pub(super) fn lock(&self) -> MutexGuard<'_, Server> {
        self.0.lock().unwrap()
    }

    pub(super) fn device(&self) -> Uuid {
        let device = Uuid::now_v7();
        self.lock().devices.insert(device.to_string());
        device
    }

    pub(super) fn text(&self, file: DosiFile) -> Option<String> {
        self.lock().files[file].as_ref()?.text.clone()
    }

    /// Another computer saved the file.
    pub(super) fn set_text(&self, file: DosiFile, text: &str) {
        self.lock().files[file] = Some(SharedText {
            text: Some(text.to_owned()),
        });
    }
}

/// What the server answers after it lost its records.
pub(super) fn lost() -> DosiLog {
    DosiLog {
        reset: true,
        ..DosiLog::default()
    }
}

pub(super) fn unanswered() -> network::Error {
    network::Error::ProjectKeysPending
}

pub(super) fn refusal() -> network::Error {
    network::Error::Backend {
        status: 400,
        message: crate::text::Text::plain("Refused"),
        limit: None,
    }
}

pub(super) fn without_storage(data: &Path, run: impl FnOnce()) {
    let shared = data.join("dosi/shared");
    let saved = shared.with_extension("saved");
    std::fs::rename(&shared, &saved).unwrap();
    std::fs::write(&shared, b"unavailable").unwrap();
    run();
    std::fs::remove_file(&shared).unwrap();
    std::fs::rename(saved, shared).unwrap();
}

pub(super) fn people(items: &[DosiItem]) -> Vec<String> {
    let texts = items.iter().filter_map(|item| match &item.body {
        DosiBody::Person { text, .. } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

pub(super) fn replies(items: &[DosiItem]) -> Vec<String> {
    let texts = items.iter().filter_map(|item| match &item.body {
        DosiBody::Text {
            text, live: false, ..
        } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

pub(super) fn notices(items: &[DosiItem], wanted: DosiTone) -> usize {
    items
        .iter()
        .filter(|item| matches!(item.body, DosiBody::Notice { tone, .. } if tone == wanted))
        .count()
}

/// Whether the question has this answer.
pub(super) fn answered(items: &[DosiItem], id: &str, with: &str) -> bool {
    items.iter().any(|item| {
        item.id == id
            && matches!(&item.body, DosiBody::Question { answer: Some(answer), .. } if answer == &[with])
    })
}

/// The items as another device has them.
pub(super) fn unnamed(mut items: Vec<DosiItem>) -> Vec<DosiItem> {
    for item in &mut items {
        item.computer = None;
    }
    items
}

pub(super) struct Rig {
    pub engine: Engine,
    pub base: PathBuf,
    pub name: &'static str,
    pub shared: Option<(Net, Uuid, Uuid)>,
    agent: Agent,
    _root: tempfile::TempDir,
}

impl Rig {
    pub(super) fn new() -> Self {
        Self::with(Agent::Claude)
    }

    pub(super) fn with(agent: Agent) -> Self {
        let root = tempfile::tempdir().unwrap();
        let base = kodosi_os::fs::canonicalize(root.path()).unwrap();
        let stub = match agent {
            Agent::Copilot => COPILOT,
            _ => CLAUDE,
        };
        kodosi_os::process::write_program(&base.join("stub"), stub).unwrap();
        let mut rig = Self {
            engine: Self::engine(&base, agent),
            base,
            name: "Studio",
            shared: None,
            agent,
            _root: root,
        };
        let tab = AgentChoiceChange::Tab { agent: Some(agent) };
        rig.engine.configure(&tab).unwrap();
        rig
    }

    fn engine(base: &Path, agent: Agent) -> Engine {
        let program = base.join("stub");
        let (data, home) = (base.join("data"), base.join("home"));
        Engine::load(&data, &home, Arc::new(Stub { agent, program }))
    }

    pub(super) fn shared(net: &Net, user: Uuid, name: &'static str) -> Self {
        let mut rig = Self::new();
        rig.name = name;
        rig.sign_in(net, user);
        rig
    }

    pub(super) fn sign_in(&mut self, net: &Net, user: Uuid) {
        self.shared = Some((net.clone(), user, net.device()));
        self.join();
    }

    pub(super) fn join(&mut self) {
        let shared = self.shared.as_ref();
        let account = shared.map(|(_, user, device)| (*user, device.to_string()));
        self.engine.share(account, || self.name.to_owned());
        self.tend();
    }

    /// The app starts again, and signs in later.
    pub(super) fn reopen(&mut self) {
        self.engine.shutdown();
        self.engine = Self::engine(&self.base, self.agent);
    }

    pub(super) fn restart(&mut self) {
        self.reopen();
        self.join();
    }

    pub(super) fn computer(&self) -> DosiComputer {
        DosiComputer {
            device: self.shared.as_ref().unwrap().2.to_string(),
            name: self.name.to_owned(),
        }
    }

    /// What the runtime does after each step, with a server that answers at once.
    pub(super) fn tend(&mut self) {
        loop {
            self.engine.tick(Instant::now());
            let out = self.engine.chat.take();
            let saves = self.engine.next_saves();
            let generation = self.engine.chat.generation();
            let Some((net, _, device)) = &self.shared else {
                return;
            };
            if out.write.is_none() && out.read.is_none() && saves.is_empty() {
                return;
            }
            if let Some(record) = out.write {
                let sequence = net.lock().write(*device, record);
                self.engine.chat.written(generation, Ok(sequence));
            }
            if let Some(after) = out.read {
                let log = net.lock().read(*device, after);
                self.engine.synced(generation, Ok(log));
            }
            for write in saves {
                let result = net.lock().save(&write);
                self.engine.saved(generation, &write.edit, Ok(result));
            }
        }
    }

    /// Goes on like the runtime does, which tends the engine before it waits.
    pub(super) async fn until(&mut self, done: impl Fn(&Self) -> bool + Send + Sync) {
        tokio::time::timeout(Duration::from_secs(10), async {
            self.tend();
            while !done(self) {
                let due = self.engine.due().unwrap_or(Instant::now() + LONG);
                if let Ok(step) = tokio::time::timeout_at(due, self.engine.next()).await {
                    step(&mut self.engine);
                }
                self.tend();
            }
        })
        .await
        .expect("the engine reaches the expected state");
    }

    pub(super) async fn idle(&mut self) {
        self.until(|rig| rig.state() == DosiState::Idle).await;
    }

    /// Until the agent works on a message that it does not answer by itself.
    pub(super) async fn busy(&mut self) {
        self.send("slow please");
        let works = |rig: &Self| {
            rig.items()
                .iter()
                .any(|item| matches!(item.body, DosiBody::Tool { .. }))
        };
        self.until(works).await;
    }

    pub(super) fn send(&mut self, text: &str) {
        self.engine.send(text, vec![], None, None, None).unwrap();
        self.tend();
    }

    pub(super) fn stop(&mut self) {
        self.engine.stop();
        self.tend();
    }

    pub(super) fn nudge(&mut self) {
        self.engine.chat.nudge(None);
        self.tend();
    }

    /// Reads what is new in the log, and works until nothing waits.
    pub(super) async fn catch_up(&mut self) {
        self.nudge();
        self.idle().await;
    }

    /// The agent of the running turn asks the person.
    pub(super) fn ask(
        &mut self,
        question: &str,
        options: [&str; 2],
        terminal: Option<(&str, [&str; 2])>,
    ) -> DosiItem {
        let owned = |words: [&str; 2]| words.map(str::to_owned).to_vec();
        let token = self.file("token");
        let keys = terminal.map_or_default(|(_, keys)| owned(keys));
        let session = terminal.map(|(session, _)| session.to_owned());
        let (question, options) = (question.to_owned(), owned(options));
        self.engine
            .ask(&token, question, options, keys, false, session)
            .unwrap();
        self.tend();
        self.items().pop().unwrap()
    }

    pub(super) async fn question(&mut self) -> DosiItem {
        self.busy().await;
        let question = self.ask("Which folder?", ["api", "web"], None);
        self.stop();
        self.idle().await;
        question
    }

    pub(super) fn answer(&mut self, question: &DosiItem, with: &str) -> crate::Result<()> {
        let answer = self.engine.answer(&question.id, vec![with.to_owned()]);
        self.tend();
        answer
    }

    /// What went to terminals since this was asked last.
    pub(super) fn typed(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.engine.typing)
            .into_iter()
            .map(|typing| (typing.session, typing.text))
            .collect()
    }

    pub(super) fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.base.join(name)).unwrap_or_default()
    }

    /// How often the agent got these words.
    pub(super) fn heard(&self, words: &str) -> usize {
        self.file("input").matches(words).count()
    }

    pub(super) fn state(&self) -> DosiState {
        self.engine.snapshot().state
    }

    pub(super) fn queued(&self) -> usize {
        self.engine.snapshot().queued.len()
    }

    pub(super) fn items(&self) -> Vec<DosiItem> {
        self.engine.snapshot().items
    }

    pub(super) fn people(&self) -> Vec<String> {
        people(&self.items())
    }
}

pub(super) struct Phone {
    pub chat: Chat,
    pub net: Net,
    pub user: Uuid,
    pub device: Uuid,
    _root: tempfile::TempDir,
}

impl Phone {
    pub(super) fn new(net: &Net, user: Uuid) -> Self {
        let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let mut phone = Self {
            chat: Chat::load(root.path()),
            net: net.clone(),
            user,
            device: net.device(),
            _root: root,
        };
        phone.restart();
        phone
    }

    pub(super) fn data(&self) -> PathBuf {
        self._root.path().to_owned()
    }

    /// The app starts again, and has not heard of the server yet.
    pub(super) fn reopen(&mut self) {
        self.chat = Chat::load(self._root.path());
        self.chat.switch_account(Some(Account {
            user: self.user,
            device: self.device.to_string(),
            computer: String::new(),
        }));
    }

    pub(super) fn restart(&mut self) {
        self.reopen();
        self.tend();
    }

    pub(super) fn without_storage(&mut self, run: impl FnOnce(&mut Self)) {
        without_storage(&self.data(), || run(self));
    }

    /// Hands words over, and returns what goes to the server first.
    pub(super) fn submit(&mut self, text: &str, to: &Rig, voice: Option<DosiVoice>) -> Output {
        let computer = Some(to.computer());
        self.chat.send(text, vec![], None, computer, voice).unwrap();
        self.chat.take()
    }

    pub(super) fn ask(&mut self, text: &str, to: &Rig) {
        let out = self.submit(text, to, None);
        self.apply(out);
    }

    pub(super) fn store(&self, record: DosiRecord) -> u64 {
        self.net.lock().write(self.device, record)
    }

    pub(super) fn written(&mut self, result: network::Result<u64>) -> Output {
        self.chat.written(self.chat.generation(), result);
        self.chat.take()
    }

    pub(super) fn accept(&mut self, record: Option<DosiRecord>) -> Output {
        let sequence = self.store(record.unwrap());
        self.written(Ok(sequence))
    }

    pub(super) fn reject(&mut self, retry: bool) -> Output {
        self.written(Err(if retry { unanswered() } else { refusal() }))
    }

    /// What the runtime does after each step, with a server that answers at once.
    pub(super) fn tend(&mut self) {
        let out = self.chat.take();
        self.apply(out);
    }

    pub(super) fn apply(&mut self, mut out: Output) {
        while out.write.is_some() || out.read.is_some() {
            let generation = self.chat.generation();
            if let Some(record) = out.write {
                let sequence = self.store(record);
                self.chat.written(generation, Ok(sequence));
            }
            if let Some(after) = out.read {
                let log = self.net.lock().read(self.device, after);
                self.chat.synced(generation, Ok(log));
            }
            out = self.chat.take();
        }
    }

    pub(super) fn act<T>(&mut self, act: impl FnOnce(&mut Chat) -> T) -> T {
        let result = act(&mut self.chat);
        self.tend();
        result
    }

    pub(super) fn nudge(&mut self) {
        self.act(|chat| chat.nudge(None));
    }

    pub(super) fn renew(&mut self) {
        self.act(Chat::renew).unwrap();
    }

    pub(super) fn take_back(&mut self, text: &str) -> crate::Result<()> {
        let said = |item: &DosiItem| people(std::slice::from_ref(item)) == [text];
        let item = self.items().into_iter().find(said).unwrap();
        self.chat.unqueue(&item.id)
    }

    /// Whether the person sees that the first message that waits is being taken back.
    pub(super) fn cancels(&self) -> bool {
        self.chat.snapshot().asks[0].cancellation.is_some()
    }

    pub(super) fn has_problem(&self) -> bool {
        self.chat.snapshot().sync_problem.is_some()
    }

    pub(super) fn items(&self) -> Vec<DosiItem> {
        self.chat.snapshot().items
    }

    pub(super) fn people(&self) -> Vec<String> {
        people(&self.items())
    }

    /// How many messages came back.
    pub(super) fn returned(&self) -> usize {
        notices(&self.items(), DosiTone::Unsent)
    }

    /// The computers that messages wait for.
    pub(super) fn waiting(&self) -> Vec<String> {
        let asks = self.chat.snapshot().asks.into_iter();
        asks.map(|ask| ask.computer.name).collect()
    }
}

/// A computer and a phone of one person.
pub(super) fn person() -> (Net, Rig, Phone) {
    let (net, user) = (Net::default(), Uuid::now_v7());
    let studio = Rig::shared(&net, user, "Studio");
    let phone = Phone::new(&net, user);
    (net, studio, phone)
}
