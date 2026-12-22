//! The host of this computer as a command uses it, and what it said so far.

use std::{
    collections::{BTreeMap, HashSet},
    io::{self, Write as _},
    path::Path,
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{print_json, render};
use crate::{Error, Result, local_host, protocol::ClientKind};

pub(super) struct Cli {
    client: local_host::Client,
    pub(super) context: Context,
    pub(super) json: bool,
}

impl Cli {
    pub(super) async fn connect(data_root: &Path, json: bool) -> Result<Self> {
        let client = local_host::connect_or_start(data_root, ClientKind::Command).await?;
        let context = Context::from_events(&client.initial_events);
        Ok(Self {
            client,
            context,
            json,
        })
    }

    /// The next event of the account that the command works with.
    pub(super) async fn next(&mut self) -> Result<Value> {
        loop {
            let mut frame = self.client.next().await?;
            if let Some(event) = frame.get_mut("event").map(Value::take)
                && self.context.observe(&event)
            {
                return Ok(event);
            }
        }
    }

    pub(super) async fn until(&mut self, kind: &str) -> Result<Value> {
        loop {
            let event = self.next().await?;
            if event["type"] == kind {
                return Ok(event);
            }
        }
    }

    pub(super) async fn request(&mut self, mut command: Value) -> Result<Value> {
        let operation = command["type"]
            .as_str()
            .ok_or_else(|| Error::Invalid("command has no type".into()))?
            .to_owned();
        let request_id = command
            .as_object_mut()
            .ok_or_else(|| Error::Invalid("command must be object".into()))?
            .entry("requestId")
            .or_insert_with(|| json!(Uuid::now_v7().to_string()))
            .as_str()
            .ok_or_else(|| Error::Invalid("requestId must be text".into()))?
            .to_owned();
        command["accountUserId"] = json!(self.context.user);
        command["accountEpoch"] = json!(self.context.epoch);
        self.client.command(command).await?;
        self.answer(&operation, &request_id).await
    }

    async fn answer(&mut self, operation: &str, request_id: &str) -> Result<Value> {
        let mut deadline = tokio::time::Instant::now() + crate::protocol::answer_time(operation);
        loop {
            let frame = tokio::time::timeout_at(deadline, self.client.next())
                .await
                .map_err(|_| {
                    Error::Other(
                        "No answer arrived in time, and Kodosi did not send the command again."
                            .into(),
                    )
                })??;
            if frame["kind"] == "rejected" && frame["requestId"] == request_id {
                return Err(Error::Other(
                    frame["message"]
                        .as_str()
                        .unwrap_or("command rejected")
                        .to_owned(),
                ));
            }
            let Some(event) = frame.get("event") else {
                continue;
            };
            if !self.context.observe(event) {
                continue;
            }
            if let Some(answer) = crate::protocol::answer(event, request_id) {
                return answer.map_err(Error::Other);
            }
            if event["requestId"] != request_id {
                continue;
            }
            if event["type"] == "sharing.waiting" {
                self.context.waited.insert(request_id.to_owned());
                deadline = tokio::time::Instant::now()
                    + crate::protocol::APPROVAL_WAIT
                    + crate::protocol::answer_time(operation);
            }
            if self.json {
                print_json(event)?;
            } else if let Some(line) = render::meanwhile(event) {
                writeln!(io::stdout().lock(), "{line}")?;
            }
        }
    }

    /// Asks the host and shows its answer.
    pub(super) async fn run(&mut self, command: Value) -> Result<()> {
        let event = self.request(command).await?;
        self.show(&event, &render::result(&event, &self.context))
    }

    pub(super) fn show(&self, value: &impl serde::Serialize, text: &str) -> Result<()> {
        super::output(value, self.json, text)
    }

    pub(super) fn show_status(&self, text: fn(&Context) -> String) -> Result<()> {
        let context = &self.context;
        self.show(
            &json!({"accountUserId":context.user,"accountEpoch":context.epoch,"sessions":context.sessions}),
            &text(context),
        )
    }
}

#[derive(Default)]
pub(super) struct Context {
    pub(super) user: Option<String>,
    pub(super) epoch: u64,
    pub(super) sessions: Vec<Value>,
    pub(super) account: Option<Value>,
    pub(super) restoring: Option<Value>,
    pub(super) friends: Vec<Value>,
    pub(super) latest: BTreeMap<String, Value>,
    pub(super) contents: BTreeMap<String, Value>,
    pub(super) waited: HashSet<String>,
}

impl Context {
    pub(super) fn names(&self) -> HashSet<&str> {
        self.sessions
            .iter()
            .filter_map(|session| session["name"].as_str())
            .collect()
    }

    fn from_events(events: &[Value]) -> Self {
        let mut value = Self::default();
        for event in events {
            value.observe(event);
        }
        value
    }

    pub(super) fn observe(&mut self, event: &Value) -> bool {
        if let Some(epoch) = event.get("accountEpoch").and_then(Value::as_u64) {
            if epoch < self.epoch {
                return false;
            }
            if epoch > self.epoch {
                self.sessions.clear();
                self.friends.clear();
                self.account = None;
                self.restoring = None;
                self.latest.clear();
                self.contents.clear();
            }
            self.epoch = epoch;
            self.user = event
                .get("accountUserId")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        let kind = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event.get("requestId").is_none() {
            self.latest.insert(kind.to_owned(), event.clone());
        }
        match event.get("type").and_then(Value::as_str) {
            Some("project.snapshot") => {
                if let Some(project) = event["content"]["projectId"].as_str() {
                    self.contents
                        .insert(project.to_owned(), event["content"].clone());
                }
            }
            Some("sessions.snapshot") => {
                self.sessions = event["sessions"].as_array().cloned().unwrap_or_default();
            }
            Some("friends.snapshot") => {
                self.friends = event["friends"].as_array().cloned().unwrap_or_default();
            }
            Some("auth.ready") => {
                self.account = Some(event.clone());
                self.restoring = None;
            }
            Some("auth.required") => {
                self.account = None;
                self.restoring = None;
            }
            Some("auth.restoring") => {
                self.restoring = Some(event.clone());
            }
            _ => {}
        }
        true
    }

    pub(super) fn session_id(&self, reference: &str) -> Result<Uuid> {
        let matches = referred(&self.sessions, ("id", "name"), reference);
        let id = only(&matches, "session", reference, "kodosi session list")?;
        Uuid::parse_str(id).map_err(|_| Error::Stale)
    }

    pub(super) fn session(&self, id: Uuid) -> Result<&Value> {
        let id = id.to_string();
        self.sessions
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(id.as_str()))
            .ok_or(Error::NotFound)
    }

    pub(super) fn incarnation(&self, id: Uuid) -> Result<String> {
        self.session(id)?
            .get("incarnationId")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or(Error::Stale)
    }
    /// A command for one session, as it runs now.
    pub(super) fn for_session(&self, kind: &str, id: Uuid) -> Result<Value> {
        let incarnation = self.incarnation(id)?;
        Ok(json!({"type":kind,"sessionId":id,"expectedRuntimeIncarnationId":incarnation}))
    }
}

pub(super) fn referred<'a>(
    entries: impl IntoIterator<Item = &'a Value>,
    (id, name): (&str, &str),
    reference: &str,
) -> Vec<&'a str> {
    let entries = entries.into_iter().filter_map(|entry| {
        Some((
            entry[id].as_str()?,
            entry[name].as_str().unwrap_or_default(),
        ))
    });
    crate::protocol::referred(reference, entries)
}

pub(super) fn only<'a>(
    matches: &[&'a str],
    kind: &str,
    reference: &str,
    list: &str,
) -> Result<&'a str> {
    match matches {
        [one] => Ok(one),
        [] => Err(Error::Invalid(format!(
            "No {kind} matches \"{reference}\". Run `{list}`."
        ))),
        _ => Err(Error::Invalid(format!(
            "More than one {kind} matches \"{reference}\". Use the ID from `{list}`."
        ))),
    }
}

pub(super) fn path(value: &Path) -> Result<String> {
    kodosi_os::fs::canonicalize(value)?
        .into_string()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path is not UTF-8").into())
}
