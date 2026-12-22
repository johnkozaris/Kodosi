use super::*;

#[test]
fn an_unavailable_one_time_rejection_never_becomes_a_permanent_rejection() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    let mut request = events(antigravity!("allow"))
        .into_iter()
        .find(|line| line["k"] == "request")
        .unwrap();
    request["p"]["options"][1]["kind"] = json!("reject_always");
    play.take(&request);
    let ask = &play.view.asks[0];
    assert_eq!(play.chat.provider_ask(&ask.id, &ChatAnswer::Always), None);
    let deny = ChatAnswer::Deny { text: None };
    let id = play.chat.provider_ask(&ask.id, &deny).unwrap().to_owned();
    assert_eq!(
        play.agent.decision(&mut play.chat, &id, &deny, None),
        Some(json!({"outcome":{"outcome":"cancelled"}}))
    );
}

#[tokio::test]
async fn antigravity_ending_a_turn_releases_the_waiting_permission_and_question() {
    use super::super::room::Asked;
    let chat = ChatHandle::spawn("acp".into(), None, None, None);
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut setup = events(&before);
    let prompt = setup.iter().find_map(|e| e.get("prompt")).unwrap().clone();
    setup[0]["start"]["prompt"] = prompt;
    assert!(report(&chat, "link", 1, vec![setup[0].clone()]).await);
    assert_eq!(commands_for(&chat, "link").await[0]["m"], "session/new");
    assert!(report(&chat, "link", 2, vec![setup[1].clone()]).await);
    assert!(
        commands_for(&chat, "link")
            .await
            .iter()
            .any(|c| c["tag"] == "prompt:1")
    );
    let permission = events(antigravity!("allow"))
        .into_iter()
        .find(|e| e["k"] == "request")
        .unwrap();
    let question = json!({"k":"request","id":1,"m":"elicitation/create","p":{
        "requestedSchema":{"properties":{"answer":{"type":"string","title":"Which one?"}}}
    }});
    assert!(report(&chat, "link", 3, vec![permission, question]).await);
    assert_eq!(snapshot(&chat).await.asks.len(), 2);
    let mut command = wait_for_ask(&chat, "link", "s1").await;
    let mut form = wait_for_ask(&chat, "link", "r1").await;
    let ended = json!({"k":"reply","tag":"prompt:1","r":{"stopReason":"cancelled"}});
    assert!(report(&chat, "link", 4, vec![ended]).await);
    let after = snapshot(&chat).await;
    assert!(after.asks.is_empty());
    assert_eq!(after.state, ChatState::Idle);
    assert!(matches!(command.try_recv(), Ok(Asked::Closed)));
    assert!(matches!(form.try_recv(), Ok(Asked::Closed)));
}

#[test]
fn antigravity_applies_only_advertised_choices_and_does_not_shadow_provider_commands() {
    let mut play = Play::antigravity(antigravity!("load"), &[]);
    assert!(play.agent.route("/effort invalid", false).is_err());
    assert!(play.agent.route("/compact", true).is_err());
    let session = play.agent.conversation().unwrap().to_owned();
    play.more(r#"{"prompt":"/effort high"}"#, &[]);
    let call = play.calls.last().unwrap().clone();
    assert_eq!(call["m"], "session/set_config_option");
    assert_eq!(
        call["p"],
        json!({"sessionId":session, "configId":"thought_level","value":"high"})
    );
    play.take(&json!({"k":"reply","tag":call["tag"],"r":{}}));
    assert!(play.view.queued.is_empty());
    let mut offered = vec![json!({"name":"compact"}); MOST_COMMANDS];
    offered.extend([json!({"name":"effort"}), json!({"name":"effort"})]);
    play.take(
        &json!({"k":"note","m":"session/update","p":{"sessionId":session,"update":{
            "sessionUpdate":"available_commands_update","availableCommands":offered
        }}}),
    );
    let mut choices = play
        .view
        .commands
        .iter()
        .filter(|command| command.name == "effort");
    assert!(choices.next().unwrap().opens.is_none() && choices.next().is_none());
    play.more(r#"{"prompt":"/effort provider action"}"#, &[]);
    assert_eq!(play.calls.last().unwrap()["m"], "session/prompt");
}

#[test]
fn antigravity_only_takes_questions_for_the_running_conversation() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    let mut request = events(antigravity!("allow"))
        .into_iter()
        .find(|e| e["k"] == "request")
        .unwrap();
    let session = request["p"]["sessionId"].take();
    request["p"]["sessionId"] = json!("another");
    play.take(&request);
    assert!(play.view.asks.is_empty());
    request["p"]["sessionId"] = session;
    play.stop();
    play.follow();
    assert_eq!(play.tools()[0].state, ToolState::Stopped);
    play.take(&request);
    assert!(play.view.asks.is_empty());
    play.take(&json!({"k":"interrupt"}));
    play.more(
        r#"{"k":"reply","tag":"prompt:1","r":{"stopReason":"cancelled"}}"#,
        &[],
    );
    assert_eq!(calls(&play, "session/cancel").len(), 1);
    assert_eq!(play.ends(), [TurnEnd::Stopped]);
    play.take(&request);
    assert!(play.view.asks.is_empty());
}

#[test]
fn antigravity_keeps_a_follow_up_until_the_agent_takes_it() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    play.more(r#"{"prompt":"Also include names."}"#, &[]);
    assert_eq!(calls(&play, "session/prompt").len(), 2);
    play.take(
        &json!({"k":"note","m":"session/update","p":{"sessionId":"other","update":{
            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"unrelated"}
        }}}),
    );
    play.take(&json!({"k":"reply","tag":"mode","r":{}}));
    play.take(&json!({"k":"reply","tag":"prompt:1","r":{"stopReason":"end_turn"}}));
    assert_eq!(play.view.queued.len(), 1);
    assert!(play.answers().is_empty());
    play.take(&json!({"k":"reply","tag":"prompt:2","e":{"message":"Too late"}}));
    assert_eq!(play.view.queued[0].said, "Also include names.");
    assert_eq!(play.view.queued[0].given, None);
    assert_eq!(play.people().len(), 1);
}

#[test]
fn antigravity_does_not_repeat_an_unconfirmed_follow_up_after_reconnect() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    play.more("{\"prompt\":\"Unconfirmed\"}\n{\"prompt\":\"Next\"}", &[]);
    let session = play.agent.conversation().unwrap().to_owned();
    assert_eq!(calls(&play, "session/prompt").len(), 2);
    play.take(&json!({"k":"end"}));
    play.take(
        &json!({"k":"hello","agent":"antigravity","start":{"resume":session},
        "started":{"agentCapabilities":{"loadSession":true}}}),
    );
    let load = play.agent.commands(&mut play.chat);
    assert_eq!(load[0]["p"]["sessionId"], session);
    play.take(&json!({"k":"reply","tag":"session:load","r":{}}));
    let prompts = play.agent.commands(&mut play.chat);
    play.follow();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0]["p"]["prompt"][0]["text"], "Next");
    assert_eq!(play.view.queued.len(), 1);
    assert_eq!(play.view.queued[0].said, "Unconfirmed");
    assert!(play.view.queued[0].refused.is_some());
}

#[test]
fn antigravity_refuses_to_send_into_an_unexpected_restored_session() {
    let (before, _) = split_at(antigravity!("load"), "\"tag\":\"session:load\"");
    let mut play = Play::antigravity(&before, &[]);
    play.more(r#"{"prompt":"Waiting"}"#, &[]);
    play.take(&json!({"k":"reply","tag":"session:load","r":{"sessionId":"different"}}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    assert_eq!(play.view.queued[0].said, "Waiting");
    assert_eq!(play.agent.conversation(), None);
    assert_eq!(play.view.state, ChatState::Away);
}

#[test]
fn antigravity_keeps_usage_while_writing_and_clears_it_on_reset() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    let usage = json!({"k":"usage","t":1234,"usage":{"command":{"data":{"groups":[
        {"name":"Pro","description":"Models: Gemini 3.1 Pro","buckets":[{"window":"5h","remaining_fraction":0.75}]},
        {"name":"Other","description":"Models: Other","buckets":[{"window":"weekly","remaining_fraction":0.25}]}
    ]}}}});
    play.take(&usage);
    let reading = play.agent.plan().unwrap().reading();
    assert_eq!(reading.read_at_ms, 1234);
    assert_eq!(reading.limits.len(), 2);
    assert_eq!(play.view.facts.limits, reading.limits[..1]);
    let session = play.agent.conversation().unwrap().to_owned();
    play.take(&json!({"k":"note","m":"session/update","p":{
        "sessionId":session,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Continuing"}}
    }}));
    assert_eq!(play.agent.plan().unwrap().reading(), reading);
    assert_eq!(play.view.facts.limits, reading.limits[..1]);
    play.take(&json!({"k":"usage","t":4567,"usage":{"command":{"data":{"groups":[]}}}}));
    assert!(play.agent.plan().is_none());
    assert!(play.view.facts.limits.is_empty());
    play.take(&usage);
    play.take(&json!({"k":"reply","tag":"session:new","e":{"code":-32000}}));
    play.take(&usage);
    assert!(play.agent.plan().is_none());
    assert!(play.view.facts.limits.is_empty());
}

#[test]
fn antigravity_stops_only_the_foreground_and_still_shows_late_results() {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut play = Play::antigravity(&before, &[]);
    let session = play.agent.conversation().unwrap().to_owned();
    let update = |id: &str, status: &str| {
        json!({"k":"note","m":"session/update","p":{
            "sessionId":session,"update":{"sessionUpdate":"tool_call_update","toolCallId":id,"status":status,"name":"run_command","kind":"execute"}
        }})
    };
    play.take(&update("background", "in_progress"));
    play.take(&json!({"k":"reply","tag":"prompt:1","r":{"stopReason":"end_turn"}}));
    let old = play.view.facts.background;
    assert!(old > 0);
    play.more(r#"{"prompt":"Next"}"#, &[]);
    let say = |text: &str| {
        json!({"k":"note","m":"session/update","p":{
            "sessionId":session,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}
        }})
    };
    play.take(&say("One"));
    play.take(&update("background", "in_progress"));
    assert_eq!(play.view.now, None);
    play.take(&say(" answer"));
    assert_eq!(play.answers().last(), Some(&"One answer"));
    assert_eq!(play.view.facts.background, old);
    play.take(&update("first", "in_progress"));
    assert!(matches!(play.view.now, Some(ChatNow::Tool { .. })));
    play.take(&update("first", "completed"));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    play.take(&update("active", "in_progress"));
    play.stop();
    play.follow();
    assert_eq!(play.tools().last().unwrap().state, ToolState::Stopped);
    play.take(&update("active", "in_progress"));
    assert_eq!(play.tools().last().unwrap().state, ToolState::Stopped);
    play.take(&update("active", "completed"));
    play.take(&json!({"k":"reply","tag":"prompt:2","r":{"stopReason":"cancelled"}}));
    assert_eq!(play.tools().last().unwrap().state, ToolState::Done);
    assert_eq!(play.view.facts.background, old);
    play.take(&update("background", "completed"));
    assert_eq!(play.view.facts.background, old - 1);
    assert_eq!(play.view.now, None);
}

#[test]
fn a_person_allows_a_command_and_a_file_of_antigravity_in_the_chat() {
    let (before, after) = split_at(antigravity!("allow"), "\"answer\"");
    let mut play = Play::antigravity(&before, &[]);

    assert_eq!(play.view.state, ChatState::Asking);
    let [ask] = play.view.asks.as_slice() else {
        panic!("one question");
    };
    let AskBody::Permission { tool, always, .. } = &ask.body else {
        panic!("a permission");
    };
    assert_eq!(
        (tool.name.as_str(), tool.state),
        ("run_command", ToolState::Asking)
    );
    assert!(matches!(&tool.detail, Some(ToolDetail::Command { command, .. }) if command == "ls"));
    assert_eq!(*always, None, "the agent offers to allow only this call");

    play.more(&after, &[ChatAnswer::Allow, ChatAnswer::Allow]);

    let [command, write] = play.tools()[..] else {
        panic!("two calls");
    };
    assert_eq!(command.state, ToolState::Done);
    assert!(
        matches!(&command.detail, Some(ToolDetail::Command { output, .. }) if output == "a.txt"),
        "the output without the agent's times and exit code: {:?}",
        command.detail
    );
    assert_eq!(
        (write.kind, write.target.as_str(), write.state),
        (ToolKind::Write, "notes.txt", ToolState::Done)
    );
    assert!(matches!(
        &write.detail,
        Some(ToolDetail::Change { files }) if files[0].path == "/home/ana/work/notes.txt" && files[0].added == 1 && files[0].removed == 0
    ));
    assert_eq!(play.answers(), ["I listed the files and wrote notes.txt."]);
    assert!(
        matches!(&play.view.items[1].body, ChatBody::Reasoning { text, live: false } if text == "I will list the files first.")
    );
    assert!(
        !transcript(&play.view, &[])
            .unwrap()
            .contains("I will list the files first.")
    );
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.state, ChatState::Idle);
    let facts = &play.view.facts;
    assert_eq!(
        (facts.model.as_deref(), facts.effort.as_deref(), facts.mode),
        (Some("gemini-3.1-pro"), Some("low"), Some(ChatMode::Ask))
    );
}

#[test]
fn a_restored_antigravity_loads_its_conversation_with_its_history() {
    let play = Play::antigravity(antigravity!("load"), &[]);

    let load = calls(&play, "session/load");
    assert_eq!(load.len(), 1);
    let session = load[0]["p"]["sessionId"]
        .as_str()
        .expect("the conversation");
    assert_eq!(play.agent.conversation(), Some(session));
    assert_eq!(
        play.people(),
        ["Change a.txt to two, then read missing.txt."]
    );
    assert_eq!(
        play.tools()
            .iter()
            .map(|tool| (tool.name.as_str(), tool.state))
            .collect::<Vec<_>>(),
        [
            ("read_file", ToolState::Done),
            ("edit_file", ToolState::Done),
            ("run_command", ToolState::Failed)
        ]
    );
    assert_eq!(play.answers(), ["a.txt now says two."]);
}

#[test]
fn an_antigravity_restore_never_substitutes_a_new_conversation() {
    let (replay, _) = split_at(antigravity!("load"), "\"tag\":\"session:load\"");
    let mut rejected = Play::antigravity(&replay, &[]);
    let history = rejected
        .people()
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    rejected.more(
        r#"{"k":"reply","tag":"session:load","t":2,"e":{"message":"The requested conversation could not be loaded."}}"#,
        &[],
    );
    rejected.more(
        r#"{"k":"note","m":"session/update","p":{"sessionId":"unrelated","update":{"sessionUpdate":"user_message_chunk","content":{"type":"text","text":"late update"}}}}"#,
        &[],
    );

    let mut hello: Value = serde_json::from_str(replay.lines().next().unwrap()).unwrap();
    hello["started"]["agentCapabilities"]["loadSession"] = json!(false);
    let unsupported = Play::antigravity(&hello.to_string(), &[]);
    for play in [&rejected, &unsupported] {
        assert!(
            calls(play, "session/new").is_empty(),
            "a restore is not a new conversation"
        );
        assert!(play.view.items.iter().any(|item| matches!(
            &item.body, ChatBody::Note { note: ChatNote::Failed { error, .. } } if !error.is_empty()
        )), "the failure is visible");
        assert!(
            !play.agent.is_linked(),
            "no prompts go to an unloaded conversation"
        );
    }
    assert!(!history.is_empty());
    assert_eq!(
        rejected.people(),
        history,
        "keep history that the provider already replayed"
    );
}

#[test]
fn antigravity_shows_sent_message_and_thinking_immediately_on_dispatch() {
    let mut play = Play::new(Box::new(Antigravity::default()));
    play.take(&json!({"k": "hello", "agent": "antigravity", "folder": "/tmp"}));
    drop(play.agent.commands(&mut play.chat));
    play.take(&json!({"k": "reply", "tag": "session:new", "r": {"sessionId": "s1"}}));
    drop(play.agent.commands(&mut play.chat));
    play.follow();

    let queued = play
        .chat
        .queue("idk".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();

    assert_eq!(commands.len(), 1);
    assert_eq!(commands[0]["m"], "session/prompt");
    assert!(
        play.view.queued.is_empty(),
        "dispatched prompt must not linger in queued"
    );
    assert_eq!(play.view.state, ChatState::Working);
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    assert_eq!(play.view.items.len(), 1);
    assert_eq!(play.view.items[0].id, queued);
    assert!(matches!(&play.view.items[0].body, ChatBody::Person { text, .. } if text == "idk"));
}
