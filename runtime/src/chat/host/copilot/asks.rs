//! What Copilot asks a person, and what it hears.

use std::collections::HashMap;

use serde_json::{Value, json};
use url::Url;

use super::{Copilot, Helper, MOST_REQUESTS, tools::change};
use crate::chat::{
    facts::ChatMode,
    host::{
        MOST_TEXT,
        agent::{list, text},
        asks::{Ask, Reply},
        cut::start_of,
        form::Form,
        state::Chat,
    },
    items::ChatBody,
    questions::{AskAlways, AskBody, ChatAnswer, ChatQuestion, PlanChoice},
    steps::{ChatTool, ToolDetail, ToolState},
};

pub(super) fn helper_call<'a>(
    helpers: &'a HashMap<String, Helper>,
    call: &str,
) -> Option<(&'a Helper, &'a ChatTool)> {
    helpers.values().find_map(|helper| {
        helper
            .calls
            .iter()
            .find(|(key, _)| key == call)
            .map(|(_, tool)| (helper, tool))
    })
}

fn plan_choice(action: &str) -> Option<PlanChoice> {
    match action {
        "interactive" => Some(PlanChoice::Go),
        "autopilot" => Some(PlanChoice::Alone),
        "autopilot_fleet" => Some(PlanChoice::Helpers),
        "exit_only" => Some(PlanChoice::Leave),
        _ => None,
    }
}

pub(super) const NOT_APPROVED: &str = "Plan not approved. User feedback:";
const NOT_APPROVED_END: &str = "Please update the plan based on this feedback and try again.";

/// The words with which the person refused a step or sent a plan back. While they were new, their answer
/// showed them.
pub(super) fn refusal(earlier: &Value) -> Option<&str> {
    let result = &earlier["data"]["result"];
    let words = match text(earlier, "type") {
        "permission.completed" => text(result, "feedback"),
        "tool.execution_complete" => {
            text(result, "content").strip_circumfix(NOT_APPROVED, NOT_APPROVED_END)?
        }
        _ => return None,
    };
    Some(words.trim()).filter(|words| !words.is_empty())
}

/// The answers to a form, as Copilot tells them to its model: a line for each field, after its title.
pub(super) fn answered(questions: &[ChatQuestion], told: &str) -> Option<Vec<String>> {
    let fields = told.strip_prefix("User responded:")?;
    let answer = |question: &ChatQuestion| {
        let titles = [question.question.as_str(), question.header.as_str()];
        let mut lines = fields.lines();
        let answer = lines.find_map(|line| {
            let mut titles = titles.iter();
            titles.find_map(|title| line.strip_prefix(title)?.strip_prefix(": "))
        });
        answer.unwrap_or_default().to_owned()
    };
    Some(questions.iter().map(answer).collect())
}

/// What the person can allow for the whole session: what they see of it, and what Copilot hears.
fn for_session(request: &Value, step: &ChatTool) -> Option<(AskAlways, Value)> {
    let approve = |approval| json!({"kind": "approve-for-session", "approval": approval});
    match text(request, "kind") {
        "shell" if request["canOfferSessionApproval"] == true => {
            let commands = list(request, "commands")
                .map(|command| text(command, "identifier"))
                .filter(|id| !id.is_empty())
                .collect::<Vec<_>>();
            let rule = AskAlways::rule(commands.join(", "), true)?;
            let commands = json!({"kind": "commands", "commandIdentifiers": commands});
            Some((rule, approve(commands)))
        }
        "write" if request["canOfferSessionApproval"] == true => {
            let edits = AskAlways::Mode {
                mode: ChatMode::Edits,
                session: true,
            };
            Some((edits, approve(json!({"kind": "write"}))))
        }
        "url" if request["requestSandboxBypass"] != true => {
            let origin = Url::parse(text(request, "url")).ok()?.origin();
            let domain = origin.is_tuple().then(|| origin.ascii_serialization())?;
            let hears = json!({"kind": "approve-for-session", "domain": domain});
            Some((AskAlways::rule(domain, true)?, hears))
        }
        "mcp" => {
            let Some(ToolDetail::Mcp { server, tool, .. }) = &step.detail else {
                return None;
            };
            let rule = AskAlways::rule(format!("{server} · {tool}"), true)?;
            // The request names the tool as its model does. A rule goes by the name that its server gave it.
            let server = request["serverName"].as_str()?;
            let tool = json!({"kind": "mcp", "serverName": server, "toolName": tool});
            Some((rule, approve(tool)))
        }
        _ => None,
    }
}

impl Copilot {
    pub(super) fn close_finished(&self, chat: &mut Chat, completed: Option<&str>) {
        chat.close_asks(|ask| {
            let of_helper = ask.is_permission() && ask.item.is_none();
            completed == Some(ask.call.as_str())
                || of_helper && helper_call(&self.helpers, &ask.call).is_none()
        });
    }

    fn waiting(&self, chat: &Chat, name: &str) -> Option<(String, String)> {
        let item = chat
            .items()
            .iter()
            .rev()
            .find_map(|item| match &item.body {
                ChatBody::Tool { tool }
                    if tool.name == name
                        && tool.state.is_open()
                        && !matches!(tool.detail, Some(ToolDetail::Mcp { .. })) =>
                {
                    Some(&item.id)
                }
                _ => None,
            })?;
        let call = self.items.name_of(item)?;
        let asks = chat.asks.iter().any(|ask| ask.call == *call);
        (!asks).then(|| (call.clone(), item.clone()))
    }

    pub(super) fn ask(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let request = &event["request"];
        let call = text(request, "toolCallId");
        if !chat.asks.has_room(ask) || call.is_empty() {
            return;
        }
        let given = change(text(request, "diff"), text(request, "fileName"));
        let (item, mut tool, helper) = if let Some(item) = self.items.get(call).cloned() {
            let Some(tool) = chat.tool(&item).cloned() else {
                return;
            };
            (Some(item), tool, String::new())
        } else if let Some((helper, pending)) = helper_call(&self.helpers, call) {
            let task = chat
                .tool(&helper.item)
                .map_or_default(|task| task.target.clone());
            (None, pending.clone(), task)
        } else {
            return;
        };
        if given.is_some() {
            tool.detail.clone_from(&given);
        }
        let (always, lasting) = for_session(request, &tool).unzip();
        let mut yes = vec![(
            ChatAnswer::Allow,
            Reply::Hears(json!({"kind": "approve-once"})),
        )];
        yes.extend(lasting.map(|hears| (ChatAnswer::Always, Reply::Hears(hears))));
        let shell = text(request, "kind") == "shell";
        let command = request["fullCommandText"].as_str().filter(|_| shell);
        let Some(body) = AskBody::permission(tool, command, &request["args"], always, helper)
        else {
            // Copilot handles requests the extension leaves unanswered.
            return;
        };
        if let (Some(item), Some(_)) = (&item, &given) {
            chat.change_tool(item, |tool| tool.detail = given);
        }
        chat.ask(Ask {
            yes,
            no: Some(json!({"kind": "reject"})),
            no_because: Some(|words| json!({"kind": "reject", "feedback": words})),
            stop: Some(json!({"kind": "reject"})),
            ..Ask::new(ask, call, item, body)
        });
    }

    pub(super) fn form(&self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let Some((questions, form)) = Form::copilot(&event["form"]) else {
            return;
        };
        if !chat.asks.has_room(ask) {
            return;
        }
        let (call, item) = self.waiting(chat, "ask_user").unzip();
        let body = AskBody::Question { questions };
        chat.ask(Ask {
            fields: Some(Box::new(form)),
            no: Some(json!({"action": "decline"})),
            stop: Some(json!({"action": "cancel"})),
            ..Ask::new(ask, &call.unwrap_or_default(), item, body)
        });
    }

    pub(super) fn waits_for(&mut self, request: &str, call: &str) {
        if request.is_empty() {
            return;
        }
        if self.requests.len() >= MOST_REQUESTS {
            self.requests.pop_front();
        }
        self.requests
            .push_back((request.to_owned(), call.to_owned()));
    }

    pub(super) fn plan(&mut self, chat: &mut Chat, event: &Value) {
        let ask = text(event, "ask");
        let plan = &event["plan"];
        let shown = Some(text(plan, "planContent"))
            .filter(|shown| !shown.trim().is_empty())
            .unwrap_or_else(|| text(plan, "summary"));
        if !chat.asks.has_room(ask) || shown.trim().is_empty() {
            return;
        }
        let recommended = text(plan, "recommendedAction");
        let mut actions = list(plan, "actions")
            .filter_map(Value::as_str)
            .filter_map(|action| Some((plan_choice(action)?, action.to_owned())))
            .collect::<Vec<_>>();
        actions.sort_by_key(|(_, action)| *action != recommended);
        let (call, item) = self.waiting(chat, "exit_plan_mode").unzip();
        let body = AskBody::Plan {
            text: start_of(shown, MOST_TEXT).to_owned(),
            choices: actions.iter().map(|(choice, _)| *choice).collect(),
        };
        let call = call.unwrap_or_default();
        self.waits_for(text(plan, "requestId"), &call);
        let yes = actions.into_iter().map(|(choice, action)| {
            let mut hears = json!({"approved": true, "selectedAction": action});
            if matches!(choice, PlanChoice::Alone | PlanChoice::Helpers) {
                hears["autoApproveEdits"] = true.into();
            }
            (ChatAnswer::Plan { choice }, Reply::Hears(hears))
        });
        chat.ask(Ask {
            yes: yes.collect(),
            no: Some(json!({"approved": false})),
            no_because: Some(|words| json!({"approved": false, "feedback": words})),
            stop: Some(json!({"approved": false})),
            ..Ask::new(ask, &call, item, body)
        });
    }

    pub(super) fn decided(&self, chat: &mut Chat, data: &Value) {
        let call = text(data, "toolCallId");
        let result = text(&data["result"], "kind");
        let state = if result.starts_with("approved") {
            ToolState::Running
        } else if result == "cancelled" {
            ToolState::Stopped
        } else {
            ToolState::Denied
        };
        if let Some(item) = self.items.get(call) {
            chat.go_on(item, state);
        }
        chat.close_asks(|ask| ask.is_permission() && ask.call == call);
    }

    /// The person answered a form or a plan in the terminal, or there and here.
    pub(super) fn settled(&mut self, chat: &mut Chat, data: &Value) {
        let request = text(data, "requestId");
        let mut requests = self.requests.iter();
        let Some(at) = requests.position(|(known, _)| known == request) else {
            return;
        };
        let Some((_, call)) = self.requests.remove(at) else {
            return;
        };
        let refused =
            data["approved"] == false || matches!(text(data, "action"), "decline" | "cancel");
        chat.end_ask(
            |ask| !ask.is_permission() && ask.call == call,
            |_| {
                if refused {
                    (ToolState::Denied, None)
                } else {
                    (ToolState::Running, Some(data.clone()))
                }
            },
        );
    }
}
