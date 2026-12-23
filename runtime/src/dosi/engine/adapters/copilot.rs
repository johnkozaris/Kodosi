//! Copilot CLI as a server that speaks JSON-RPC over its standard input and output.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use super::{Adapter, Choice, Event, Framing, Input, Launch, owned, some_text, text};
use crate::agents::server::COPILOT_SERVER;

const LOST: [&str; 3] = [
    "session not found",
    "failed to load session",
    "no conversation found",
];

#[derive(Default)]
pub(super) struct Copilot {
    last_request: u64,
    setup: Option<Setup>,
    session: Option<String>,
    /// The request that hands over the message of the turn, until it is answered.
    sent: Option<u64>,
    in_turn: bool,
    open: HashSet<String>,
}

/// The request that opens a session, until it is answered.
struct Setup {
    request: u64,
    resume: bool,
    params: Map<String, Value>,
    message: Option<String>,
}

impl Setup {
    const fn method(&self) -> &'static str {
        if self.resume {
            "session.resume"
        } else {
            "session.create"
        }
    }
}

fn failed(problem: Option<String>) -> Vec<Event> {
    vec![Event::TurnEnd {
        failed: true,
        problem,
    }]
}

impl Adapter for Copilot {
    fn launch(&mut self, choice: &Choice<'_>, message: Option<&str>) -> Launch {
        let given = |name: &str, value: Option<&str>| Some((name.to_owned(), json!(value?)));
        let mut params = Map::from_iter([
            (
                "workingDirectory".to_owned(),
                json!(choice.directory.to_string_lossy()),
            ),
            ("streaming".to_owned(), json!(true)),
            ("requestPermission".to_owned(), json!(false)),
            ("requestUserInput".to_owned(), json!(false)),
        ]);
        params.extend(given("sessionId", choice.conversation));
        params.extend(given("model", choice.model));
        params.extend(given("reasoningEffort", choice.effort));
        if !choice.system_prompt.is_empty() {
            let prompt = json!({"mode": "append", "content": choice.system_prompt});
            params.insert("systemMessage".to_owned(), prompt);
        }
        let first = self.set_up(Setup {
            request: 0,
            resume: choice.resume && choice.conversation.is_some(),
            params,
            message: message.map(str::to_owned),
        });
        Launch {
            arguments: owned(&[COPILOT_SERVER, &["--yolo"]].concat()),
            framing: Framing::ContentLength,
            variables: vec![("COPILOT_AUTO_UPDATE".to_owned(), "false".to_owned())],
            input: Input::Lines(Some(first)),
        }
    }

    fn sets_up(&self) -> bool {
        self.setup.is_some()
    }

    fn message(&mut self, text: &str) -> Option<String> {
        let params = json!({"sessionId": self.session.as_ref()?, "prompt": text});
        let line = self.request("session.send", params);
        self.sent = Some(self.last_request);
        self.in_turn = true;
        self.open.clear();
        Some(line)
    }

    fn interrupt(&mut self) -> Option<String> {
        let params = json!({"sessionId": self.session.as_ref()?});
        Some(self.request("session.abort", params))
    }

    fn parse(&mut self, said: &Value) -> Vec<Event> {
        let id = &said["id"];
        match said["method"].as_str() {
            Some(method) if !id.is_null() => return vec![Event::Reply(answer(id, method))],
            Some("session.event") => return self.told(&said["params"]).into_iter().collect(),
            Some(_) => return Vec::new(),
            None => {}
        }
        let id = id.as_u64();
        if let Some(setup) = self.setup.take_if(|setup| Some(setup.request) == id) {
            return self.opened(setup, said);
        }
        if self.sent.take_if(|sent| Some(*sent) == id).is_some()
            && let Some(error) = said.get("error")
        {
            self.in_turn = false;
            return failed(some_text(&error["message"]));
        }
        Vec::new()
    }
}

impl Copilot {
    fn request(&mut self, method: &str, params: Value) -> String {
        self.last_request += 1;
        json!({"jsonrpc":"2.0","id":self.last_request,"method":method,"params":params}).to_string()
    }

    fn set_up(&mut self, mut setup: Setup) -> String {
        let line = self.request(setup.method(), json!(setup.params));
        setup.request = self.last_request;
        self.setup = Some(setup);
        line
    }

    fn opened(&mut self, mut setup: Setup, answer: &Value) -> Vec<Event> {
        if let Some(error) = answer.get("error") {
            let problem = error["message"].as_str();
            let problem = problem.unwrap_or("Copilot CLI failed to start a session.");
            let lower = problem.to_ascii_lowercase();
            // Not every model takes an effort.
            if lower.contains("reasoning effort")
                && setup.params.remove("reasoningEffort").is_some()
            {
                return vec![Event::Reply(self.set_up(setup))];
            }
            if setup.resume && LOST.iter().any(|lost| lower.contains(lost)) {
                return vec![Event::ConversationLost];
            }
            return failed(Some(problem.to_owned()));
        }
        let session = answer["result"]["sessionId"].as_str();
        let Some(session) = session.filter(|session| !session.trim().is_empty()) else {
            return failed(None);
        };
        self.session = Some(session.to_owned());
        let mut events = vec![Event::Conversation(session.to_owned())];
        let line = setup.message.and_then(|message| self.message(&message));
        events.extend(line.map(Event::Reply));
        events
    }

    fn told(&mut self, params: &Value) -> Option<Event> {
        let session = params["sessionId"].as_str();
        if !self.in_turn || session.is_some_and(|session| Some(session) != self.session.as_deref())
        {
            return None;
        }
        let event = &params["event"];
        // A helper of the agent speaks to the agent, not to the person.
        if [&event["agentId"], &event["agent"]]
            .iter()
            .any(|helper| helper.as_str().is_some_and(|helper| !helper.is_empty()))
        {
            return None;
        }
        let data = &event["data"];
        let kind = event["type"].as_str()?;
        match kind {
            "assistant.message_delta"
            | "assistant.message"
            | "assistant.reasoning_delta"
            | "assistant.reasoning" => {
                // Drafts of several models. Only the one that was chosen counts.
                let draft = &data["fusion"];
                if kind != "assistant.message"
                    && !draft.is_null()
                    && some_text(&draft["commitId"]).is_none()
                {
                    return None;
                }
                self.words(kind, data)
            }
            "tool.execution_start" => {
                let name = match some_text(&data["mcpToolName"]) {
                    Some(tool) => {
                        let server = some_text(&data["mcpServerDisplayName"])
                            .or_else(|| some_text(&data["mcpServerName"]));
                        format!("mcp__{}__{tool}", server.as_deref().unwrap_or("mcp"))
                    }
                    None => text(&data["toolName"]),
                };
                Some(Event::ToolStart {
                    id: some_text(&data["toolCallId"])?,
                    name,
                    input: data["arguments"].clone(),
                })
            }
            "tool.execution_complete" => {
                let result = &data["result"];
                let output = some_text(&result["detailedContent"])
                    .or_else(|| some_text(&result["content"]))
                    .or_else(|| some_text(&data["error"]["message"]));
                Some(Event::ToolEnd {
                    id: some_text(&data["toolCallId"])?,
                    failed: !crate::chat::copilot_tool_succeeded(data),
                    output: output.unwrap_or_default(),
                })
            }
            "session.error" | "session.idle" => {
                self.in_turn = false;
                self.sent = None;
                let failed = kind == "session.error";
                let problem = some_text(&data["message"]).or_else(|| some_text(&data["errorType"]));
                Some(Event::TurnEnd {
                    failed,
                    problem: problem.filter(|_| failed),
                })
            }
            _ => None,
        }
    }

    fn words(&mut self, kind: &str, data: &Value) -> Option<Event> {
        let thought = kind.starts_with("assistant.reasoning");
        let done = !kind.ends_with("_delta");
        let (name, id) = if thought {
            ("summary", &data["reasoningId"])
        } else {
            ("message", &data["messageId"])
        };
        let block = format!("{name}:{}", some_text(id)?);
        let text = text(&data[if done { "content" } else { "deltaContent" }]);
        let was_open = done && self.open.remove(&block);
        if text.is_empty() && !was_open {
            return None;
        }
        if !done {
            self.open.insert(block.clone());
        }
        Some(Event::Words {
            block,
            text,
            thought,
            done,
        })
    }
}

fn answer(id: &Value, method: &str) -> String {
    if method == "permission.request" {
        return json!({"jsonrpc":"2.0","id":id,"result":{"kind":"approved"}}).to_string();
    }
    let error = json!({"code":-32601,"message":"Kodosi does not answer this request."});
    json!({"jsonrpc":"2.0","id":id,"error":error}).to_string()
}
