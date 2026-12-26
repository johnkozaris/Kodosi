//! What Claude asks a person, and what it hears.

use serde_json::{Value, json};

use super::{Claude, REFUSED_WITH_WORDS, started_with, tools::described};
use crate::chat::{
    facts::{ChatMode, ChatNow},
    host::{
        agents::bodies::heard,
        asks::{Ask, Fields, Filled, Reply, answers_all},
        json::{list, text},
        places::Places,
        state::Chat,
    },
    questions::{AskAlways, AskBody, ChatAnswer, PlanChoice},
    steps::{ToolDetail, ToolKind, ToolState},
};

#[derive(Default, Clone)]
pub(super) struct Ways {
    bypass: bool,
    bypass_off: bool,
    auto_off: bool,
    before_plan: String,
}

impl Ways {
    /// Claude says what it can do, and how it was started. Gives the mode that it was started in.
    pub(super) fn greeted<'a>(&mut self, hello: &'a Value) -> Option<&'a str> {
        self.bypass |= hello["bypass"] == true;
        self.bypass_off = hello["bypassOff"] == true;
        self.auto_off = hello["autoOff"] == true;
        let has = |flag: &str| list(hello, "arguments").any(|argument| argument == flag);
        let skip = has("--dangerously-skip-permissions");
        let allow = has("--allow-dangerously-skip-permissions");
        let mode = started_with(hello, "--permission-mode");
        let mode = mode.map(|mode| if mode == "manual" { "default" } else { mode });
        let bypass = !self.bypass_off && (skip || allow || mode == Some("bypassPermissions"));
        self.bypass |= bypass;
        let start = if bypass && skip {
            Some("bypassPermissions")
        } else {
            mode
        };
        if self.before_plan.is_empty()
            && let Some(start) = start.filter(|start| *start != "plan")
        {
            start.clone_into(&mut self.before_plan);
        }
        start
    }

    fn choices(&self, no_plan: bool) -> Vec<PlanChoice> {
        let was_auto = self.before_plan == "auto";
        if no_plan {
            return vec![if was_auto && !self.auto_off {
                PlanChoice::Auto
            } else {
                PlanChoice::Ask
            }];
        }
        let first = if self.bypass {
            PlanChoice::Alone
        } else if was_auto || !self.auto_off {
            PlanChoice::Auto
        } else {
            PlanChoice::Edits
        };
        vec![first, PlanChoice::Ask]
    }

    /// What Claude hears when a person takes this choice.
    fn approval(&self, choice: PlanChoice, input: &Value) -> Value {
        let mut hears = json!({"behavior": "allow", "updatedInput": input});
        let mode = match choice {
            PlanChoice::Alone => "bypassPermissions",
            // Claude goes back to it by itself.
            PlanChoice::Auto if self.before_plan == "auto" => return hears,
            PlanChoice::Auto => "auto",
            PlanChoice::Edits => "acceptEdits",
            _ => "default",
        };
        hears["updatedPermissions"] =
            json!([{"type": "setMode", "mode": mode, "destination": "session"}]);
        hears
    }

    pub(super) fn saw(&mut self, mode: &str, from: &str) {
        if mode == "bypassPermissions" || from == "bypassPermissions" {
            self.bypass = true;
        }
        if mode != "plan" && !mode.is_empty() {
            mode.clone_into(&mut self.before_plan);
        } else if mode == "plan" && !from.is_empty() && from != "plan" {
            from.clone_into(&mut self.before_plan);
        }
    }
}

/// The questions as Claude asked them. It gets them back with the answers.
struct Questions(Value);

impl Fields for Questions {
    fn fill(&self, answer: &ChatAnswer) -> Filled {
        let ChatAnswer::Answers { answers } = answer else {
            return Filled::Not;
        };
        let questions = list(&self.0, "questions").collect::<Vec<_>>();
        if !answers_all(answers, questions.len()) {
            return Filled::Wrong;
        }
        let mut input = self.0.clone();
        input["answers"] = json!({});
        for (question, answer) in questions.into_iter().zip(answers) {
            let Some(heard) = heard(question, answer) else {
                return Filled::Wrong;
            };
            input["answers"][text(question, "question")] = heard.join(", ").into();
        }
        Filled::Hears(json!({"behavior": "allow", "updatedInput": input}))
    }
}

pub(super) fn mode(name: &str) -> Option<ChatMode> {
    Some(match name {
        "default" => ChatMode::Ask,
        "acceptEdits" => ChatMode::Edits,
        "plan" => ChatMode::Plan,
        "auto" => ChatMode::Auto,
        "dontAsk" => ChatMode::Rules,
        "bypassPermissions" => ChatMode::Unrestricted,
        _ => return None,
    })
}

fn always(suggestion: &Value) -> Option<AskAlways> {
    let session = match text(suggestion, "destination") {
        "session" => true,
        "userSettings" | "projectSettings" | "localSettings" => false,
        _ => return None,
    };
    // A single suggestion can grant multiple rules. Only return an update
    // when its complete scope fits the offer a person sees.
    let label = match text(suggestion, "type") {
        "addRules" if text(suggestion, "behavior") == "allow" => {
            let [rule] = suggestion.get("rules")?.as_array()?.as_slice() else {
                return None;
            };
            let tool = rule.get("toolName")?.as_str()?;
            let content = rule.get("ruleContent")?.as_str()?;
            if tool.is_empty() || content.is_empty() {
                return None;
            }
            format!("{tool}({content})")
        }
        "setMode" => {
            return Some(AskAlways::Mode {
                mode: mode(text(suggestion, "mode"))?,
                session,
            });
        }
        "addDirectories" => {
            let [folder] = suggestion.get("directories")?.as_array()?.as_slice() else {
                return None;
            };
            folder.as_str()?.to_owned()
        }
        _ => return None,
    };
    AskAlways::rule(label, session)
}

impl Claude {
    pub(super) fn ask(&mut self, chat: &mut Chat, event: &Value) {
        let (id, call) = (text(event, "ask"), text(event, "call"));
        if !chat.asks.has_room(id) {
            return;
        }
        self.saw_mode(chat, event);
        let input = &event["input"];
        let asking = described(text(event, "tool"), input, &Places::of(chat));
        let mut yes = Vec::new();
        let mut fields = None;
        let body = match asking.detail {
            // Claude would not hear a yes.
            _ if event["terminal"] == true => AskBody::Terminal,
            Some(ToolDetail::Question { questions, .. }) => {
                fields = Some(Box::new(Questions(input.clone())) as Box<dyn Fields>);
                AskBody::Question { questions }
            }
            Some(ToolDetail::Plan { text }) => {
                let choices = self.ways.choices(text.trim().is_empty());
                yes.extend(choices.iter().map(|&choice| {
                    let hears = self.ways.approval(choice, input);
                    (ChatAnswer::Plan { choice }, Reply::Hears(hears))
                }));
                AskBody::Plan { text, choices }
            }
            _ => {
                yes.push((
                    ChatAnswer::Allow,
                    Reply::Hears(json!({"behavior": "allow"})),
                ));
                let offer = list(event, "suggestions").next();
                let offer = offer.and_then(|offer| Some((offer, always(offer)?)));
                let always = offer.map(|(offer, always)| {
                    let hears = json!({"behavior": "allow", "updatedPermissions": [offer]});
                    yes.push((ChatAnswer::Always, Reply::Hears(hears)));
                    always
                });
                let helper = self.helpers.get(text(event, "agent"));
                let helper = helper.map_or_default(|helper| helper.task.clone());
                let command = (asking.kind == ToolKind::Command).then(|| text(input, "command"));
                let reason = command.map_or_default(|_| text(input, "description"));
                let Some(body) =
                    AskBody::permission(asking, command, input, always, helper, reason)
                else {
                    // The hook falls back to Claude's own prompt.
                    return;
                };
                body
            }
        };
        let refusal = |words| json!({"behavior": "deny", "message": words, "interrupt": true});
        chat.ask(Ask {
            yes,
            fields,
            no: Some(refusal("The person did not allow this.")),
            no_because: Some(|words| {
                let message = format!("{REFUSED_WITH_WORDS}{words}");
                json!({"behavior": "deny", "message": message})
            }),
            stop: Some(refusal("The person stopped the turn.")),
            helper: text(event, "agent").to_owned(),
            ..Ask::new(id, call, self.item_of(call).cloned(), body)
        });
    }

    pub(super) fn decided(&mut self, chat: &mut Chat, event: &Value) {
        let id = text(event, "id");
        self.saw_mode(chat, event);
        Self::close(chat, id);
        let Some(item) = self.item_of(id).cloned() else {
            return;
        };
        if text(event, "decision") == "accept" {
            chat.go_on(&item, ToolState::Running);
            self.now = Some(ChatNow::Tool { item });
        } else {
            chat.go_on(&item, ToolState::Denied);
        }
    }

    pub(super) fn close(chat: &mut Chat, call: &str) {
        chat.close_asks(|ask| !call.is_empty() && ask.call == call);
    }
}
