//! What Codex asks, and what it hears for each answer.

use serde_json::{Map, Value, json};

use super::{Codex, IMPLEMENT, tools::plain};
use crate::chat::{
    facts::ChatMode,
    host::{
        MOST_QUESTIONS,
        agents::bodies::{heard, question},
        asks::{Ask, Fields, Filled, Reply, answers_all, ask_name, refusal_words},
        json::{list, text},
        state::Chat,
    },
    questions::{AskAlways, AskBody, ChatAnswer, PlanChoice},
    steps::{ChatTool, ToolDetail, ToolKind, ToolState},
};
use crate::text::Text;

impl Codex {
    pub(super) fn offer_plan(&mut self, chat: &mut Chat, turn: &Value) {
        let Some(item) = self.plan.take() else {
            return;
        };
        let mut waiting = chat.queue.active().iter();
        if text(turn, "status") != "completed"
            || chat.facts().mode != Some(ChatMode::Plan)
            || waiting.any(|message| !message.shown.terminal)
        {
            return;
        }
        let Some(ToolDetail::Plan { text }) = chat.tool(&item).and_then(|tool| tool.detail.clone())
        else {
            return;
        };
        let id = format!("plan:{item}");
        if chat.asks.has_room(&id) {
            let choice = PlanChoice::Go;
            let body = AskBody::Plan {
                text,
                choices: vec![choice],
            };
            chat.ask(Ask {
                yes: vec![(ChatAnswer::Plan { choice }, Reply::Message(IMPLEMENT))],
                no: Some(Value::Null),
                stop: Some(Value::Null),
                then: [ToolState::Done; 2],
                ..Ask::new(&id, "", Some(item), body)
            });
            self.asks_there = true;
        }
    }

    pub(super) fn request(&self, chat: &mut Chat, event: &Value, at: u64) {
        let Some(ask) = chat.asks.name(&event["id"]) else {
            return;
        };
        let params = &event["p"];
        if !self.is_ours(params) {
            return;
        }
        let command = match text(event, "m") {
            "item/commandExecution/requestApproval" => Some(plain(text(params, "command"))),
            "item/fileChange/requestApproval" => None,
            "item/tool/requestUserInput" => return questions(chat, &ask, params, at),
            "item/permissions/requestApproval" | "mcpServer/elicitation/request" => {
                return terminal_question(chat, &ask);
            }
            _ => return,
        };
        let Some(item) = self.items.get(text(params, "itemId")).cloned() else {
            return terminal_question(chat, &ask);
        };
        let offered = params["availableDecisions"].as_array().map(Vec::as_slice);
        if command.is_some()
            && (!params["additionalPermissions"].is_null()
                || !params["networkApprovalContext"].is_null()
                || offered.is_some_and(|options| {
                    !options.iter().any(|value| value == "accept")
                        || !options.iter().any(|value| value == "cancel")
                }))
        {
            return terminal_question(chat, &ask);
        }
        let Some(tool) = chat.tool(&item).cloned() else {
            return terminal_question(chat, &ask);
        };
        let command = command.as_deref();
        let (always, offer) = match command {
            Some(command) => command_offer(offered.unwrap_or_default(), command),
            None => {
                let target = params["grantRoot"].as_str().unwrap_or(&tool.target);
                AskAlways::rule(target.to_owned(), true)
                    .map(|rule| (rule, json!("acceptForSession")))
            }
        }
        .unzip();
        let reason = text(params, "reason");
        let Some(body) = AskBody::permission(tool, command, params, always, String::new(), reason)
        else {
            return terminal_question(chat, &ask);
        };
        let hears = |decision| Reply::Hears(json!({"decision": decision}));
        let mut yes = vec![(ChatAnswer::Allow, hears(json!("accept")))];
        yes.extend(offer.map(|offer| (ChatAnswer::Always, hears(offer))));
        chat.ask(Ask {
            yes,
            no: Some(json!({"decision": "cancel"})),
            stop: Some(json!({"decision": "cancel"})),
            ..Ask::new(&ask, "", Some(item), body)
        });
    }

    /// Somebody answered a question, here or in the terminal.
    pub(super) fn resolved(&self, chat: &mut Chat, request: &Value) {
        let Some(ask) = ask_name(request) else {
            return;
        };
        let stopped = self.turn.as_ref().is_some_and(|turn| turn.stopped);
        chat.end_ask(
            |open| open.id == ask,
            |open| {
                let state = match open.body {
                    AskBody::Permission { .. } => ToolState::Running,
                    AskBody::Question { .. } if stopped => ToolState::Stopped,
                    _ => ToolState::Done,
                };
                (state, None)
            },
        );
    }
}

/// A question that only the terminal can answer.
fn terminal_question(chat: &mut Chat, ask: &str) {
    chat.ask(Ask::new(ask, "", None, AskBody::Terminal));
}

fn questions(chat: &mut Chat, ask: &str, params: &Value, at: u64) {
    let given = list(params, "questions")
        .take(MOST_QUESTIONS + 1)
        .collect::<Vec<_>>();
    if given.is_empty()
        || given.len() > MOST_QUESTIONS
        || given.iter().any(|question| question["isSecret"] == true)
    {
        return terminal_question(chat, ask);
    }
    let questions = given
        .iter()
        .map(|each| question(each, false))
        .collect::<Vec<_>>();
    let tool = ChatTool {
        target: questions[0].question.clone(),
        ..ChatTool::new("request_user_input", ToolKind::Question, ToolState::Asking)
    };
    let item = chat.push(at, tool);
    let given = given.into_iter().cloned().collect();
    chat.ask(Ask {
        fields: Some(Box::new(Questions(given))),
        then: [ToolState::Done; 2],
        ..Ask::new(ask, "", Some(item), AskBody::Question { questions })
    });
}

/// The questions as Codex asked them.
struct Questions(Vec<Value>);

impl Fields for Questions {
    /// Words instead of an answer go to the first question.
    fn fill(&self, answer: &ChatAnswer) -> Filled {
        let given = match (answer, refusal_words(answer)) {
            (ChatAnswer::Answers { answers }, _) if answers_all(answers, self.0.len()) => {
                let answers = self.0.iter().zip(answers);
                let heard = answers.map(|(question, given)| heard(question, given));
                heard.collect::<Option<Vec<_>>>()
            }
            (_, Some(words)) => {
                let mut given = vec![Vec::new(); self.0.len()];
                given[0] = vec![words.to_owned()];
                Some(given)
            }
            _ => None,
        };
        let Some(given) = given else {
            return Filled::Wrong;
        };
        let answers = self
            .0
            .iter()
            .map(|question| text(question, "id"))
            .zip(given);
        let answers = answers.map(|(id, given)| (id.to_owned(), json!({"answers": given})));
        Filled::Hears(json!({"answers": answers.collect::<Map<_, _>>()}))
    }

    fn shown(&self, hears: &Value) -> Vec<Text> {
        let given = self.0.iter().map(|question| {
            let given = &hears["answers"][text(question, "id")];
            let given = list(given, "answers").filter_map(Value::as_str);
            Text::verbatim(given.collect::<Vec<_>>().join(", "))
        });
        given.collect()
    }
}

fn command_offer(options: &[Value], command: &str) -> Option<(AskAlways, Value)> {
    // The session choice has a narrower lifetime than an exec policy change.
    if let Some(option) = options.iter().find(|value| *value == "acceptForSession") {
        return Some((AskAlways::rule(command.to_owned(), true)?, option.clone()));
    }
    options.iter().find_map(|decision| {
        let words = decision
            .pointer("/acceptWithExecpolicyAmendment/execpolicy_amendment")?
            .as_array()?;
        let words = words
            .iter()
            .map(Value::as_str)
            .collect::<Option<Vec<_>>>()?;
        Some((AskAlways::rule(words.join(" "), false)?, decision.clone()))
    })
}
