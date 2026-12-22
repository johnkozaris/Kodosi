use super::*;

impl Codex {
    pub(super) fn offer_plan(&mut self, chat: &mut Chat, turn: &Value) {
        let Some(item) = self.plan.take() else {
            return;
        };
        if text(turn, "status") != "completed"
            || chat.facts().mode != Some(ChatMode::Plan)
            || chat.queued().iter().any(|queued| !queued.terminal)
            || self.said.is_some()
        {
            return;
        }
        let Some(ToolDetail::Plan { text }) = chat.tool(&item).and_then(|tool| tool.detail.clone())
        else {
            return;
        };
        let ask = format!("plan:{item}");
        if chat.can_ask(&ask) {
            let body = AskBody::Plan {
                text,
                choices: vec![PlanChoice::Go],
            };
            self.asked.open(chat, &ask, Some(item), body, Ask::Plan);
        }
    }

    pub(super) fn close_plan(&mut self, chat: &mut Chat) -> Vec<String> {
        let Some(plan) = self.asked.find(|ask| matches!(ask, Ask::Plan)) else {
            return Vec::new();
        };
        self.asked
            .settle(chat, &plan, |_| (ToolState::Done, Vec::new()))
    }

    fn terminal_question(&mut self, chat: &mut Chat, ask: &str) {
        self.asked
            .open(chat, ask, None, AskBody::Terminal, Ask::Terminal);
    }

    pub(super) fn request(&mut self, chat: &mut Chat, event: &Value) {
        let Some(ask) = event
            .get("id")
            .and_then(ask_name)
            .filter(|id| chat.can_ask(id))
        else {
            return;
        };
        let params = event.get("p").unwrap_or(&Value::Null);
        if !self.is_ours(params) {
            return;
        }
        let command = match text(event, "m") {
            "item/commandExecution/requestApproval" => Some(text(params, "command")),
            "item/fileChange/requestApproval" => None,
            "item/tool/requestUserInput" => return self.question(chat, &ask, event, params),
            "item/permissions/requestApproval" | "mcpServer/elicitation/request" => {
                return self.terminal_question(chat, &ask);
            }
            _ => return,
        };
        let Some(item) = self.items.get(text(params, "itemId")).cloned() else {
            return self.terminal_question(chat, &ask);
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
            return self.terminal_question(chat, &ask);
        }
        let Some(tool) = chat.tool(&item).cloned() else {
            return self.terminal_question(chat, &ask);
        };
        let (always, offer) = match command {
            Some(command) => command_offer(offered.unwrap_or_default(), command),
            None => {
                let target = params["grantRoot"].as_str().unwrap_or(&tool.target);
                AskAlways::rule(target.to_owned(), true)
                    .map(|rule| (rule, json!("acceptForSession")))
            }
        }
        .unzip();
        let Some(body) = AskBody::permission(tool, command, always, String::new()) else {
            return self.terminal_question(chat, &ask);
        };
        self.asked
            .open(chat, &ask, Some(item), body, Ask::Approval { offer });
    }

    fn question(&mut self, chat: &mut Chat, ask: &str, event: &Value, params: &Value) {
        let given = list(params, "questions")
            .take(MOST_QUESTIONS + 1)
            .collect::<Vec<_>>();
        if given.is_empty()
            || given.len() > MOST_QUESTIONS
            || given
                .iter()
                .any(|question| question.get("isSecret").and_then(Value::as_bool) == Some(true))
        {
            return self.terminal_question(chat, ask);
        }
        let questions = given
            .iter()
            .map(|each| question(each, false))
            .collect::<Vec<_>>();
        let at = event.get("t").and_then(Value::as_u64).unwrap_or_default();
        let item = chat.push(
            at,
            ChatBody::Tool {
                tool: Box::new(ChatTool {
                    target: questions[0].question.clone(),
                    ..ChatTool::new("request_user_input", ToolKind::Question, ToolState::Asking)
                }),
            },
        );
        let ids = given
            .iter()
            .map(|question| text(question, "id").to_owned())
            .collect();
        let body = AskBody::Question { questions };
        self.asked
            .open(chat, ask, Some(item), body, Ask::Question { ids });
    }
}

pub(super) fn answers_for(questions: &[String], answer: &ChatAnswer) -> Option<Value> {
    let given = match answer {
        ChatAnswer::Answers { answers } if answers_all(answers, questions.len()) => answers.clone(),
        _ => {
            let mut given = vec![Vec::new(); questions.len()];
            given[0] = vec![refusal_words(answer)?.to_owned()];
            given
        }
    };
    let answers = questions
        .iter()
        .zip(given)
        .map(|(id, labels)| (id.clone(), json!({"answers": labels})))
        .collect::<Map<_, _>>();
    Some(json!({"answers": answers}))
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
