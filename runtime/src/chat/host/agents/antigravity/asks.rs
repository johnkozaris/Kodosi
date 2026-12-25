//! What Antigravity asks a person, and what it hears.

use serde_json::{Value, json};

use super::{
    Antigravity, FORM,
    tools::{ASK_QUESTION, command_line, news},
};
use crate::chat::{
    host::{
        MOST_OPTIONS,
        agents::form::Form,
        asks::{Ask, Reply},
        json::{list, text},
        places::Places,
        state::Chat,
    },
    questions::{AskAlways, AskBody, ChatAnswer},
    steps::{ChatTool, ToolKind, ToolState},
};

pub(in crate::chat::host) fn unanswered(method: &str) -> Value {
    if method == FORM {
        json!({"action": "cancel"})
    } else {
        json!({"outcome": {"outcome": "cancelled"}})
    }
}

impl Antigravity {
    pub(super) fn request(&mut self, chat: &mut Chat, event: &Value, at: u64) {
        let Some(ask) = chat.asks.name(&event["id"]) else {
            return;
        };
        let params = &event["p"];
        let form = text(event, "m") == FORM;
        // ACP scopes permissions to a session. MCP elicitation can omit
        // the session ID, but still belongs to the active turn only.
        if self.turn.as_ref().is_none_or(|turn| turn.stopped)
            || match params.get("sessionId") {
                Some(id) => id.as_str() != self.conversation.as_deref(),
                None => !form,
            }
        {
            return;
        }
        self.begin(chat, at);
        self.finish_writing(chat);
        if form {
            self.form(chat, &ask, params, at);
        } else {
            self.permission(chat, &ask, params, at);
        }
    }

    fn permission(&mut self, chat: &mut Chat, ask: &str, params: &Value, at: u64) {
        let call = &params["toolCall"];
        let options = list(params, "options")
            .take(MOST_OPTIONS)
            .collect::<Vec<_>>();
        let item = self.item_of(chat, text(call, "toolCallId"), call, at);
        let places = Places::of(chat);
        chat.change_tool(&item, |tool| {
            news(tool, call, &places);
        });
        let Some(tool) = chat.tool(&item).cloned() else {
            return;
        };
        let hears = |kind: &str| {
            let option = options.iter().find(|option| text(option, "kind") == kind)?;
            let chosen = json!({"outcome": "selected", "optionId": option.get("optionId")?});
            Some(json!({"outcome": chosen}))
        };
        let always = hears("allow_always").zip(AskAlways::rule(tool.target.clone(), false));
        let (hears_always, always) = always.unzip();
        let yes = [
            (ChatAnswer::Allow, hears("allow_once")),
            (ChatAnswer::Always, hears_always),
        ];
        let yes = yes
            .into_iter()
            .filter_map(|(answer, hears)| Some((answer, Reply::Hears(hears?))));
        let (command, arguments) = (command_line(call), &call["rawInput"]);
        let Some(body) = AskBody::permission(tool, command, arguments, always, String::new(), "")
        else {
            // ACP cancels a request when the link has no decision for it.
            chat.change_tool(&item, |tool| tool.state = ToolState::Denied);
            return;
        };
        let stop = unanswered("session/request_permission");
        chat.ask(Ask {
            yes: yes.collect(),
            no: Some(hears("reject_once").unwrap_or_else(|| stop.clone())),
            stop: Some(stop),
            ..Ask::new(ask, "", Some(item), body)
        });
    }

    pub(super) fn form(&self, chat: &mut Chat, ask: &str, params: &Value, at: u64) {
        let Some((questions, form)) = Form::antigravity(params) else {
            return;
        };
        let item = self
            .items
            .get(text(params, "toolCallId"))
            .cloned()
            .unwrap_or_else(|| {
                chat.push(
                    at,
                    ChatTool::new(ASK_QUESTION, ToolKind::Question, ToolState::Asking),
                )
            });
        chat.change_tool(&item, |tool| {
            tool.kind = ToolKind::Question;
            tool.target.clone_from(&questions[0].question);
        });
        let body = AskBody::Question { questions };
        chat.ask(Ask {
            fields: Some(Box::new(form)),
            no: Some(json!({"action": "decline"})),
            stop: Some(unanswered(FORM)),
            then: [ToolState::Running, ToolState::Stopped],
            ..Ask::new(ask, "", Some(item), body)
        });
    }
}
