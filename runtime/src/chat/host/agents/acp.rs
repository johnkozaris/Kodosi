//! `kodosi acp`: runs the server of an agent in the terminal of a session, and is the link between
//! that server and the session's chat.

mod link;
mod open;
mod plans;
mod server;
mod typed;

use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::mpsc,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::antigravity::{Antigravity, FORM, SIGN_IN, can_reopen, cannot_reopen, is_signed_out};
use crate::{chat::host::asks::ask_name, clock::now_ms, text::Text};

use link::Link;
use open::Open;
use server::Server;
use typed::Typed;

const END: Duration = Duration::from_secs(5);
const MOST_LINE: usize = 8 * 1024 * 1024;
const MOST_PICTURE: usize = 4 * 1024 * 1024;
const MOST_WAITING: usize = 256;
const MOST_TITLE: usize = 120;
const NO_METHOD: i64 = -32601;

pub(crate) struct Choices {
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) mode: Option<String>,
    pub(crate) resume: Option<String>,
    pub(crate) prompt: Option<String>,
}

pub(crate) async fn run(command: Vec<String>, choices: Choices) -> Result<u8, Text> {
    let (Some(socket), Some(session)) = (
        std::env::var_os(crate::chat::host::LINK_VARIABLE).map(PathBuf::from),
        std::env::var("KODOSI_SESSION_ID")
            .ok()
            .filter(|id| Uuid::parse_str(id).is_ok()),
    ) else {
        return Err(text!(
            "Run it in a Kodosi session, whose chat shows the agent."
        ));
    };
    let Some((agent, label)) = command.first().and_then(|program| agent_of(program)) else {
        return Err(text!(
            "Kodosi runs only the server of Antigravity CLI this way: kodosi acp -- agy acp."
        ));
    };
    let start = json!({
        "model": choices.model,
        "effort": choices.effort,
        "mode": choices.mode,
        "resume": choices.resume,
        "prompt": choices.prompt,
    });
    say(&text!(
        "{agent} runs in this session's chat. Write to it there, or here and press Return.",
        agent = label
    ));
    let mut typed = Typed::default();
    loop {
        let link = Link::new(socket.clone(), session.clone());
        let server = Server::start(&command).await?;
        match relay(server, link, agent, &command[0], &start, &mut typed).await? {
            Ended::Code(code) => return Ok(code),
            Ended::SignIn => {
                say(&text!(
                    "{agent} is not signed in. Sign in with its own steps below.",
                    agent = label
                ));
                report("state=blocked:kind=auth");
                if !sign_in(&command[0]).await {
                    return Err(text!("{agent} is not signed in.", agent = label));
                }
            }
        }
    }
}

fn agent_of(program: &str) -> Option<(&'static str, &'static str)> {
    let name = Path::new(program).file_name()?.to_str()?;
    (name == "agy").then_some((Antigravity::NAME, "Antigravity CLI"))
}

fn say(text: &Text) {
    write_out(&format!("{}\n", text.in_language(crate::text::language())));
}

/// Tells the terminal how the agent is.
fn report(state: &str) {
    write_out(&format!("\x1b]7501;{state}:app=antigravity\x07"));
}

fn write_out(text: &str) {
    let mut out = io::stdout().lock();
    drop(out.write_all(text.as_bytes()));
    drop(out.flush());
}

async fn sign_in(program: &str) -> bool {
    tokio::process::Command::new(program)
        .args(["acp", "--login"])
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status()
        .await
        .is_ok_and(|status| status.success())
}

enum Ended {
    Code(u8),
    SignIn,
}

async fn relay(
    mut server: Server,
    link: Link,
    agent: &str,
    program: &str,
    start: &Value,
    typed: &mut Typed,
) -> Result<Ended, Text> {
    let greeting = json!({
        "k": "hello",
        "t": now_ms(),
        "agent": agent,
        "started": server.started.take(),
        "folder": std::env::current_dir().ok(),
        "start": start,
    });
    let reopens = can_reopen(&greeting);
    let followed = link.post(1, &[greeting]).await;
    if !followed || !reopens {
        server.end().await;
        return Err(if followed {
            cannot_reopen()
        } else {
            text!("This session's chat does not take the agent.")
        });
    }
    let mut interrupts = signal(SignalKind::interrupt())
        .map_err(|error| Text::plain(format!("The interrupt is not taken: {error}")))?;
    let lost = CancellationToken::new();
    let link = Arc::new(link);
    let (events, waiting) = mpsc::channel::<Value>(MOST_WAITING);
    let (commands_in, mut commands) = mpsc::channel::<Value>(MOST_WAITING);
    let (decided, mut decisions) = mpsc::channel::<(Value, Value)>(MOST_WAITING);
    let polling = tokio::spawn(link::poll(Arc::clone(&link), commands_in, lost.clone()));
    let posting = tokio::spawn(link::post(link, waiting, decided, lost.clone()));
    let (read_plan, requests) = mpsc::channel(1);
    let planning = tokio::spawn(plans::read_plans(
        program.to_owned(),
        requests,
        events.clone(),
    ));
    let mut relay = Relay {
        server,
        events,
        open: Open::default(),
        read_plan,
        typed,
    };
    relay.open.show();
    let ended = loop {
        let ended = tokio::select! {
            () = lost.cancelled() => Some(Ended::Code(0)),
            message = relay.server.output.next() => match message {
                Some(message) => relay.heard(message).await,
                None => Some(Ended::Code(0)),
            },
            command = commands.recv() => match command {
                Some(command) => relay.command(command).await,
                None => Some(Ended::Code(0)),
            },
            Some((id, decision)) = decisions.recv() => {
                if let Some(ask) = ask_name(&id) {
                    relay.open.asks.remove(&ask);
                }
                relay.say(&json!({"id": id, "result": decision})).await
            }
            written = relay.typed.next() => match written {
                Some(words) => relay.tell(json!({"k": "typed", "t": now_ms(), "text": words})).await,
                None => Some(Ended::Code(0)),
            },
            _ = interrupts.recv() => {
                if relay.open.is_busy() {
                    relay.tell(json!({"k": "interrupt", "t": now_ms()})).await
                } else {
                    Some(Ended::Code(130))
                }
            }
        };
        relay.open.show();
        if let Some(ended) = ended {
            break ended;
        }
    };
    polling.abort();
    planning.abort();
    let Relay {
        server,
        events,
        open,
        ..
    } = relay;
    let code = server.end().await;
    if matches!(ended, Ended::Code(_)) {
        drop(events.send(json!({"k": "end", "t": now_ms()})).await);
    }
    drop(events);
    drop(tokio::time::timeout(END, posting).await);
    open.close();
    Ok(match ended {
        Ended::Code(0) => Ended::Code(code),
        ended => ended,
    })
}

struct Relay<'a> {
    server: Server,
    events: mpsc::Sender<Value>,
    open: Open,
    read_plan: mpsc::Sender<()>,
    typed: &'a mut Typed,
}

impl Relay<'_> {
    /// Tells the chat.
    async fn tell(&self, event: Value) -> Option<Ended> {
        let told = self.events.send(event).await;
        told.is_err().then_some(Ended::Code(1))
    }

    /// Tells the server of the agent.
    async fn say(&mut self, message: &Value) -> Option<Ended> {
        let said = self.server.say(message).await;
        said.is_err().then_some(Ended::Code(1))
    }

    /// Passes on what the server says.
    async fn heard(&mut self, mut message: Value) -> Option<Ended> {
        let mut part = |name: &str| message.get_mut(name).map(Value::take);
        let (id, params) = (part("id"), part("params").unwrap_or_default());
        let at = now_ms();
        match (part("method"), id) {
            (Some(method), Some(id))
                if method == "session/request_permission" || method == FORM =>
            {
                if let Some(ask) = ask_name(&id) {
                    self.open.asks.insert(ask, method == FORM);
                }
                self.tell(json!({"k": "request", "t": at, "id": id, "m": method, "p": params}))
                    .await
            }
            (Some(_), Some(id)) => {
                let error =
                    json!({"code": NO_METHOD, "message": "Kodosi does not offer this method."});
                self.say(&json!({"id": id, "error": error})).await
            }
            (Some(method), None) => {
                if method == "session/update" {
                    self.open.hears(&params);
                }
                if let Some(title) = session_title(&params) {
                    write_out(&format!("\x1b]2;{title}\x07"));
                }
                self.tell(json!({"k": "note", "t": at, "m": method, "p": marked(params)}))
                    .await
            }
            (None, Some(id)) => {
                let (result, error) = (part("result"), part("error").unwrap_or_default());
                self.answered(id.as_u64()?, result, error).await
            }
            (None, None) => None,
        }
    }

    async fn answered(
        &mut self,
        number: u64,
        mut result: Option<Value>,
        error: Value,
    ) -> Option<Ended> {
        let method = self.open.calls.remove(&number)?;
        let opens = matches!(&*method, "session/new" | "session/load");
        let failed = result.as_ref().is_none_or(Value::is_null);
        let closed = method == "session/load" && failed && !is_signed_out(&error);
        let ended = method == "session/prompt" && self.open.end_turn(number, result.as_mut());
        let began = opens && result.is_some();
        if began {
            self.typed.listen();
        }
        let told = self
            .tell(json!({"k": "reply", "t": now_ms(), "n": number, "r": result, "e": error}))
            .await;
        if closed {
            say(&cannot_reopen());
            return Some(Ended::Code(1));
        }
        if told.is_none() && (began || ended) {
            let _ = self.read_plan.try_send(());
        }
        told
    }

    /// Passes on what the chat wants of the server.
    async fn command(&mut self, mut command: Value) -> Option<Ended> {
        let method = command["m"].as_str().unwrap_or_default().to_owned();
        if method == SIGN_IN {
            return Some(if self.typed.listens() {
                Ended::Code(1)
            } else {
                Ended::SignIn
            });
        }
        let params = command["p"].take();
        let mut message = json!({"method": method});
        if let Some(number) = command["n"].as_u64() {
            if method == "session/prompt" {
                self.open.begin_turn(number, params["sessionId"].clone());
            }
            self.open.calls.insert(number, method);
            message["id"] = number.into();
        }
        if !params.is_null() {
            message["params"] = params;
        }
        self.say(&message).await
    }
}

/// Names the pictures so that the host finds them.
fn marked(mut value: Value) -> Value {
    fn mark(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                if fields.get("type").and_then(Value::as_str) == Some("image")
                    && let Some(Value::String(data)) = fields.remove("data")
                    && data.len() <= MOST_PICTURE
                {
                    fields.insert("picture".to_owned(), Value::String(data));
                }
                fields.values_mut().for_each(mark);
            }
            Value::Array(items) => items.iter_mut().for_each(mark),
            _ => {}
        }
    }
    mark(&mut value);
    value
}

fn session_title(params: &Value) -> Option<String> {
    let update = &params["update"];
    if update["sessionUpdate"] != "session_info_update" {
        return None;
    }
    let title = update["title"].as_str()?.chars();
    let title = title.filter(|character| !character.is_control());
    Some(title.take(MOST_TITLE).collect())
}
