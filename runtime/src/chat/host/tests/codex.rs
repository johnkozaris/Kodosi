use super::*;

#[test]
fn codex_ignores_items_from_a_reverted_turn_after_history_arrives() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"old"}}));
    codex_note(&mut play, "thread/reverted", json!({}));
    let calls = play.agent.commands(&mut play.chat);
    play.take(&json!({"k":"reply","tag":calls[0]["tag"],"r":{"data":[]}}));
    codex_note(
        &mut play,
        "item/completed",
        json!({
            "turnId":"old","item":{"id":"old-output","type":"agentMessage","text":"earlier draft"}
        }),
    );
    assert!(play.answers().is_empty());
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"new"}}));
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"new","status":"completed"}}),
    );
    codex_note(
        &mut play,
        "item/completed",
        json!({
            "turnId":"old","item":{"id":"late","type":"agentMessage","text":"earlier draft"}
        }),
    );
    assert!(play.answers().is_empty());
}

#[test]
fn codex_uses_the_requested_command_and_the_offered_permission_duration() {
    let amendment =
        json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["cargo","check"]}});
    for (extra, session) in [
        (vec![amendment.clone(), json!("acceptForSession")], true),
        (vec![amendment.clone()], false),
    ] {
        let mut play = Play::codex(&[], &[]);
        let thread = play.agent.conversation().unwrap().to_owned();
        let actual = "printf 'first'\ncat ./stamp.txt";
        codex_note(
            &mut play,
            "item/started",
            json!({"item":{
                "type":"commandExecution","id":"job","command":actual,"status":"inProgress",
                "commandActions":[{"type":"read","path":"stamp.txt","command":"cat ./stamp.txt"}]
            }}),
        );
        assert!(
            matches!(&play.tools()[0].detail, Some(ToolDetail::Command { command, .. }) if command == actual)
        );
        let mut decisions = vec![json!("accept"), json!("cancel")];
        decisions.extend(extra);
        let mut request = json!({
            "k":"request","m":"item/commandExecution/requestApproval","id":7,
            "p":{"threadId":thread,"itemId":"job","command":"cargo check --all","availableDecisions":decisions}
        });
        let mut restricted = request.clone();
        restricted["p"]["availableDecisions"] = json!(["cancel"]);
        play.take(&restricted);
        assert_eq!(play.view.asks[0].body, AskBody::Terminal);
        request["p"]["networkApprovalContext"] = json!({"host":"example.org","protocol":"https"});
        play.take(&request);
        assert_eq!(play.view.asks[0].body, AskBody::Terminal);
        request["p"]["networkApprovalContext"] = Value::Null;
        play.take(&request);
        let AskBody::Permission { tool, always, .. } = &play.view.asks[0].body else {
            panic!("a permission");
        };
        assert_eq!(tool.kind, ToolKind::Command);
        assert!(
            matches!(&tool.detail, Some(ToolDetail::Command { command, .. }) if command == "cargo check --all")
        );
        let label = if session {
            "cargo check --all"
        } else {
            "cargo check"
        };
        assert_eq!(*always, AskAlways::rule(label.into(), session));
        let decision = if session {
            json!("acceptForSession")
        } else {
            amendment.clone()
        };
        assert_eq!(
            play.agent
                .decision(&mut play.chat, "r7", &ChatAnswer::Always, None),
            Some(json!({"decision":decision}))
        );
    }
}

#[test]
fn terminal_only_codex_questions_keep_their_fields_out_of_chat_until_resolved() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"active"}}));
    play.take(&json!({
        "k":"request","m":"item/tool/requestUserInput","id":7,
        "p":{"threadId":thread,"questions":[{"id":"key","isSecret":true,"question":"only in terminal"}]}
    }));
    assert_eq!(play.view.state, ChatState::Asking);
    assert_eq!(play.view.asks[0].body, AskBody::Terminal);
    assert!(
        !serde_json::to_string(&play.view)
            .unwrap()
            .contains("only in terminal")
    );
    assert!(
        play.agent
            .decision(&mut play.chat, "r7", &ChatAnswer::Allow, None)
            .is_none()
    );
    assert!(
        matches!(play.agent.stop(&mut play.chat), Stop::Command(command) if command["m"]=="turn/interrupt")
    );
    codex_note(&mut play, "serverRequest/resolved", json!({"requestId":7}));
    assert!(play.view.asks.is_empty());
    assert_eq!(play.view.state, ChatState::Working);
}

#[test]
fn codex_keeps_string_and_numeric_questions_separate() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    for id in [json!(7), json!("7")] {
        play.take(&json!({
            "k":"request","m":"item/tool/requestUserInput","id":id,
            "p":{"threadId":thread,"questions":[{"id":"test","question":"Which file?"}]}
        }));
    }
    assert_eq!(play.view.asks.len(), 2);
    let second = play.view.asks[1].clone();
    codex_note(&mut play, "serverRequest/resolved", json!({"requestId":7}));
    assert_eq!(play.view.asks, [second]);
    codex_note(
        &mut play,
        "serverRequest/resolved",
        json!({"requestId":"7"}),
    );
    assert!(play.view.asks.is_empty());
}

#[test]
fn codex_reloads_the_reverted_thread_without_replaying_withdrawn_answers() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    let follow = json!({"k":"reply","tag":format!("follow:{thread}"),"r":{}});
    play.take(&follow);
    let history = |play: &mut Play| {
        let calls = play.agent.commands(&mut play.chat);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0]["m"], "thread/turns/list");
        assert_eq!(calls[0]["p"]["threadId"], thread);
        calls[0]["tag"].clone()
    };
    let before = history(&mut play);
    let kept = json!({"id":"one","status":"completed","items":[
        {"type":"agentMessage","id":"a","text":"First."}
    ]});
    let removed = json!({"id":"two","status":"completed","items":[
        {"type":"agentMessage","id":"b","text":"Withdrawn."}
    ]});
    for turn in [&kept, &removed] {
        codex_note(&mut play, "turn/completed", json!({"turn":turn}));
    }
    assert_eq!(play.answers(), ["First.", "Withdrawn."]);
    let old = play.view.destination.clone();
    play.take(&json!({"k":"note","m":"thread/reverted","p":{"threadId":"other"}}));
    assert_eq!(play.view.destination, old);
    codex_note(&mut play, "thread/reverted", json!({}));
    assert_ne!(play.view.destination, old);
    assert!(play.answers().is_empty());
    let after = history(&mut play);
    play.take(&json!({"k":"reply","tag":before,"r":{"data":[removed,kept]}}));
    assert!(play.answers().is_empty());
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"three"}}));
    codex_note(
        &mut play,
        "item/started",
        json!({
            "turnId":"three",
            "item":{"type":"agentMessage","id":"c","text":"Edited."}
        }),
    );
    play.take(&json!({"k":"reply","tag":after,"r":{"data":[kept]}}));
    assert_eq!(play.answers(), ["First.", "Edited."]);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.state, ChatState::Working);
}

#[test]
fn older_codex_turns_precede_live_work_and_cannot_follow_a_conversation_switch() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let turn = |id: &str| {
        json!({"id":id,"status":"completed","items":[
            {"id":id,"type":"agentMessage","text":id}
        ]})
    };
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[turn("Recent")],"nextCursor":"page2"}}));
    let calls = play.agent.commands(&mut play.chat);
    assert_eq!(calls[0]["p"]["cursor"], "page2");
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"new"}}));
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"itemId":"current","turnId":"new","delta":"Live"}),
    );
    play.take(&json!({"k":"reply","tag":calls[0]["tag"],"r":{
        "data":[turn("Earlier")],"nextCursor":"page3"
    }}));
    assert_eq!(play.answers(), ["Earlier", "Recent", "Live"]);
    assert_eq!(play.view.state, ChatState::Working);
    let next = play.agent.commands(&mut play.chat);
    assert_eq!(next[0]["p"]["cursor"], "page3");
    open_thread(&mut play, "other");
    play.take(&json!({"k":"reply","tag":next[0]["tag"],"r":{"data":[turn("Stale")]}}));
    assert!(play.answers().is_empty());
}

#[test]
fn codex_keeps_the_sender_of_a_retained_prompt_only_by_its_provider_id() {
    let mut play = Play::codex(&[], &[]);
    play.chat
        .queue("Continue".to_owned(), Some(sam()), Vec::new())
        .unwrap();
    let calls = play.agent.commands(&mut play.chat);
    assert_eq!(calls[0]["m"], "turn/start");
    let prompt = |id: &str| {
        json!({
            "type":"userMessage", "id":id, "content":[{"type":"text","text":"Continue"}]
        })
    };
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":prompt("original")}),
    );
    let sender = |item: &ChatItem| match &item.body {
        ChatBody::Person { by, .. } => by.clone(),
        _ => panic!("expected a prompt"),
    };
    assert_eq!(sender(&play.view.items[0]), Some(sam()));
    codex_note(&mut play, "thread/reverted", json!({}));
    let earlier = play.agent.commands(&mut play.chat);
    codex_note(&mut play, "thread/reverted", json!({}));
    let current = play.agent.commands(&mut play.chat);
    let page = |tag: &Value| {
        json!({"k":"reply","tag":tag,"r":{"data":[
            {"id":"one","status":"completed","items":[prompt("original"),prompt("other")]}
        ]}})
    };
    play.take(&page(&earlier[0]["tag"]));
    assert!(play.people().is_empty());
    play.take(&page(&current[0]["tag"]));
    assert_eq!(sender(&play.view.items[0]), Some(sam()));
    assert_eq!(sender(&play.view.items[1]), None);

    codex_note(&mut play, "thread/reverted", json!({}));
    open_thread(&mut play, "other");
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":prompt("original")}),
    );
    assert_eq!(sender(&play.view.items[0]), None);
}

#[test]
fn codex_reverting_a_prompt_retires_old_work_and_keeps_the_restored_settings() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"old"}}));
    codex_note(
        &mut play,
        "thread/tokenUsage/updated",
        json!({"tokenUsage":{"last":{"totalTokens":900},"modelContextWindow":1000}}),
    );
    codex_note(
        &mut play,
        "thread/settings/updated",
        json!({"threadSettings":{"model":"restored"}}),
    );
    play.chat
        .queue("For the old prompt".to_owned(), None, Vec::new())
        .unwrap();
    codex_note(&mut play, "thread/reverted", json!({}));
    let calls = play.agent.commands(&mut play.chat);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["m"], "thread/turns/list");
    assert!(play.view.queued[0].refused.is_some());
    assert_eq!(play.view.facts.model.as_deref(), Some("restored"));
    assert!(play.view.facts.context.is_none());
    assert_eq!(play.view.state, ChatState::Idle);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"old","status":"interrupted"}}),
    );
    assert!(play.ends().is_empty());
}

#[test]
fn codex_never_routes_on_the_first_of_two_loaded_roots_or_a_late_turn_start() {
    let mut play = Play::new(Box::new(Codex::default()));
    play.take(&json!({"k":"hello","agent":"codex"}));
    play.take(&json!({"k":"reply","tag":"loaded","r":{"data":["old","current"]}}));
    for id in ["old", "current"] {
        play.take(&json!({"k":"reply","tag":format!("root:{id}"),"r":{"thread":{"id":id,"ephemeral":false}}}));
        assert_eq!(play.agent.conversation(), None);
    }
    open_thread(&mut play, "current");
    play.take(&json!({"k":"hello","agent":"codex"}));
    play.take(&json!({"k":"reply","tag":"loaded","r":{"data":["a","b","c","d","e","f","g","h","current"]}}));
    play.take(&json!({"k":"reply","tag":"root:current","r":{"thread":{"id":"current","ephemeral":false}}}));
    assert_eq!(play.agent.conversation(), Some("current"));
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"done"}}));
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"done","status":"failed","error":{"message":"No room left"}}}),
    );
    assert!(
        transcript(&play.view, &[])
            .unwrap()
            .contains("No room left")
    );
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"live"}}));
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"done"}}));
    play.stop();
    assert!(
        play.calls
            .iter()
            .any(|c| c["m"] == "turn/interrupt" && c["p"]["turnId"] == "live")
    );
}

#[test]
fn codex_opens_the_only_root_when_another_loaded_thread_cannot_be_read() {
    let mut play = Play::new(Box::new(Codex::default()));
    play.take(&json!({"k":"hello","agent":"codex"}));
    play.take(&json!({"k":"reply","tag":"loaded","r":{"data":["current","gone"]}}));
    let calls = play.agent.commands(&mut play.chat);
    for call in calls.iter().filter(|call| call["m"] == "thread/read") {
        let id = &call["p"]["threadId"];
        let mut reply = json!({"k":"reply","tag":call["tag"]});
        if id == "gone" {
            reply["e"] = json!({"message":"thread not loaded"});
        } else {
            reply["r"] = json!({"thread":{"id":id,"ephemeral":false}});
        }
        play.take(&reply);
    }
    assert_eq!(play.agent.conversation(), Some("current"));
}

#[test]
fn codex_ignores_a_thread_lookup_overtaken_by_a_new_conversation() {
    let mut play = Play::codex(&[], &[]);
    play.take(&json!({"k":"note","m":"thread/goal/cleared","p":{"threadId":"earlier"}}));
    let calls = play.agent.commands(&mut play.chat);
    let lookup = calls
        .iter()
        .find(|call| call["m"] == "thread/read")
        .unwrap();
    open_thread(&mut play, "current");
    play.take(
        &json!({"k":"reply","tag":lookup["tag"],"r":{"thread":{"id":"earlier","ephemeral":false}}}),
    );
    assert_eq!(play.agent.conversation(), Some("current"));
}

#[test]
fn codex_does_not_dispatch_queued_work_into_a_different_conversation() {
    let mut play = Play::codex(&[], &[]);
    play.chat
        .queue("First project only".to_owned(), None, Vec::new())
        .unwrap();
    open_thread(&mut play, "second");
    let commands = play.agent.commands(&mut play.chat);
    assert!(commands.iter().all(|call| call["m"] != "turn/start"));
    assert!(play.view.queued[0].refused.is_some());
}

#[test]
fn codex_retries_a_late_resume_failure_once_even_if_the_first_turn_already_ended() {
    let mut play = Play::codex(&[], &[]);
    open_thread(&mut play, "fresh");
    let first = play.agent.commands(&mut play.chat);
    let resume = first
        .iter()
        .find(|call| call["m"] == "thread/resume")
        .unwrap();
    for status in ["active", "idle"] {
        codex_note(
            &mut play,
            "thread/status/changed",
            json!({"status":{"type":status}}),
        );
    }
    let failure = json!({"k":"reply","tag":resume["tag"],"e":{"message":"no rollout found for thread id fresh"}});
    play.take(&failure);
    let again = play.agent.commands(&mut play.chat);
    assert_eq!(again.as_slice(), std::slice::from_ref(resume));
    play.take(&failure);
    assert!(play.agent.commands(&mut play.chat).is_empty());
}

#[test]
fn codex_follows_only_the_last_thread_in_a_batch() {
    let mut play = Play::codex(&[], &[]);
    open_thread(&mut play, "first");
    open_thread(&mut play, "second");
    let commands = play.agent.commands(&mut play.chat);
    let followed: Vec<_> = commands
        .iter()
        .filter(|call| call["m"] == "thread/resume")
        .map(|call| call["p"]["threadId"].as_str().unwrap())
        .collect();
    assert_eq!(followed, ["second"]);
}

#[test]
fn codex_finishes_image_views_without_a_status_field() {
    let mut play = Play::codex(&[], &[]);
    let seen = json!({"item":{"type":"imageView","id":"seen","path":"sketch.png"}});
    codex_note(&mut play, "item/started", seen.clone());
    codex_note(&mut play, "item/completed", seen);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"a","status":"completed"}}),
    );
    assert_eq!(play.tools()[0].state, ToolState::Done);
}

#[test]
fn codex_applies_a_late_steering_reply_only_to_its_original_turn() {
    for accepted in [false, true] {
        let mut play = Play::codex(&[], &[]);
        codex_note(&mut play, "turn/started", json!({"turn":{"id":"first"}}));
        play.chat
            .queue("More detail".to_owned(), None, Vec::new())
            .unwrap();
        let steer = play.agent.commands(&mut play.chat);
        assert_eq!(steer[0]["m"], "turn/steer");
        codex_note(
            &mut play,
            "turn/completed",
            json!({"turn":{"id":"first","status":"completed"}}),
        );
        codex_note(&mut play, "turn/started", json!({"turn":{"id":"next"}}));
        let mut reply = json!({"k":"reply","tag":steer[0]["tag"]});
        if accepted {
            reply["r"] = json!({"turnId":"first"});
        } else {
            reply["e"] = json!({"message":"turn ended"});
        }
        play.take(&reply);
        if accepted {
            assert!(play.chat.queued().is_empty());
            assert!(play.agent.commands(&mut play.chat).is_empty());
        } else {
            let retry = play.agent.commands(&mut play.chat);
            assert_eq!(retry.len(), 1);
            assert_eq!(retry[0]["p"]["expectedTurnId"], "next");
        }
    }
}

#[test]
fn codex_retains_the_newest_root_when_discovery_replies_arrive_in_reverse_order() {
    let mut play = Play::codex(&[], &[]);
    for id in ["earlier", "current", "helper"] {
        play.take(&json!({"k":"note","m":"thread/status/changed","p":{"threadId":id,"status":{"type":"active"}}}));
    }
    let reads = play.agent.commands(&mut play.chat);
    assert_eq!(reads.len(), 3);
    for call in reads.iter().rev() {
        let id = &call["p"]["threadId"];
        let mut thread = json!({"id":id,"ephemeral":false});
        if id == "helper" {
            thread["parentThreadId"] = json!("current");
        }
        play.take(&json!({"k":"reply","tag":call["tag"],"r":{"thread":thread}}));
    }
    assert_eq!(play.agent.conversation(), Some("current"));
}

#[test]
fn codex_recovers_replies_between_live_commands_without_reordering_them() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    codex_note(
        &mut play,
        "thread/status/changed",
        json!({"status":{"type":"active"}}),
    );
    assert!(
        play.agent
            .commands(&mut play.chat)
            .iter()
            .any(|call| call["m"] == "thread/resume")
    );
    let question = json!({"id":"q","type":"userMessage","content":[{"type":"text","text":"Check the files."}]});
    let command =
        |id| json!({"id":id,"type":"commandExecution","command":id,"status":"inProgress"});
    let update = |id, text| json!({"id":id,"type":"agentMessage","phase":"commentary","text":text});
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"now"}}));
    for item in [question.clone(), command("first"), command("second")] {
        codex_note(
            &mut play,
            "item/started",
            json!({"turnId":"now","item":item}),
        );
    }
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"turnId":"now","itemId":"final","delta":"Both "}),
    );
    let ids = play
        .view
        .items
        .iter()
        .map(|item| item.id.clone())
        .collect::<Vec<_>>();
    play.take(&json!({"k":"reply","tag":format!("follow:{thread}"),"r":{}}));
    let calls = play.agent.commands(&mut play.chat);
    let request = calls
        .iter()
        .find(|call| call["m"] == "thread/turns/list")
        .unwrap();
    let page = json!({"k":"reply","tag":request["tag"],"r":{"data":[
        {"id":"now","status":"inProgress","items":[question, update("a","Checking."), command("second"),
            command("first"), update("b","I found two."), update("final","Both files.")]},
        {"id":"old","status":"completed","items":[update("earlier","Previous.")]}
    ]}});
    play.take(&page);
    play.take(&page);
    assert_eq!(
        play.answers(),
        ["Previous.", "Checking.", "I found two.", "Both "]
    );
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.people(), ["Check the files."]);
    assert_eq!(play.tools().len(), 2);
    assert!(
        play.tools()
            .iter()
            .all(|tool| tool.state == ToolState::Running)
    );
    for (id, index) in ids.iter().zip([2, 4, 5, 7]) {
        assert_eq!(play.view.items[index].id, *id);
    }
    codex_note(
        &mut play,
        "item/completed",
        json!({"turnId":"now","item":update("final","Both files.")}),
    );
    assert_eq!(play.answers().last(), Some(&"Both files."));
}

#[test]
fn codex_recovers_the_new_turn_when_the_previous_one_is_already_visible() {
    let mut play = Play::codex(&[], &[]);
    let answer = |id, text| json!({"id":id,"type":"agentMessage","text":text});
    let first = json!({"id":"first","status":"completed","items":[answer("one","First.")]});
    codex_note(&mut play, "turn/completed", json!({"turn":first}));
    let end = play.view.items.last().unwrap().id.clone();
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"second"}}));
    let tool = json!({"id":"cmd","type":"commandExecution","command":"ls","status":"inProgress"});
    codex_note(
        &mut play,
        "item/started",
        json!({"turnId":"second","item":tool}),
    );
    let history = json!({"k":"reply","tag":format!("history:{}", play.chat.destination()),"r":{"data":[
        {"id":"second","status":"inProgress","items":[answer("comment","Checking."),tool,answer("live","Two ")]},
        first
    ]}});
    play.take(&history);
    play.take(&history);
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"turnId":"second","itemId":"live","delta":"files."}),
    );
    assert_eq!(play.answers(), ["First.", "Checking.", "Two files."]);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.items[1].id, end);
    assert_eq!(play.tools().len(), 1);
    assert_eq!(play.tools()[0].state, ToolState::Running);
}

#[test]
fn codex_replaying_an_overlapping_review_worker_does_not_steal_the_review_turn() {
    let mut play = Play::codex(&[], &[]);
    let prompt =
        json!({"id":"ask","type":"userMessage","content":[{"type":"text","text":"Review"}]});
    let enter = json!({"id":"enter","type":"enteredReviewMode","review":"Check the patch."});
    let result = json!({"id":"res","type":"agentMessage","text":"Looks good."});
    let worker =
        json!({"id":"worker","rootTurnId":"review","status":"interrupted","items":[prompt]});
    let review = json!({"id":"review","status":"completed","items":[enter, result]});
    let later = json!({"id":"later","status":"completed","items":[
        {"id":"two","type":"agentMessage","text":"Follow-up."}
    ]});
    let tag = format!("history:{}", play.chat.destination());
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[review, worker]}}));
    codex_note(&mut play, "turn/completed", json!({"turn":later}));
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[later, review, worker]}}));
    assert_eq!(play.ends(), [TurnEnd::Done, TurnEnd::Done]);
    assert_eq!(play.answers(), ["Looks good.", "Follow-up."]);
}

#[test]
fn codex_can_finish_a_fragment_from_the_first_history_page() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
    let delta = |text| json!({"turnId":"work","itemId":"reply","delta":text});
    codex_note(&mut play, "item/agentMessage/delta", delta("files."));
    let row = play.view.items[0].id.clone();
    let compact = json!({"id":"automatic","type":"contextCompaction"});
    codex_note(
        &mut play,
        "item/completed",
        json!({"turnId":"work","item":compact}),
    );
    let history = |text| {
        json!({"k":"reply","tag":format!("history:{}", play.chat.destination()),"r":{"data":[
            {"id":"work","status":"inProgress","items":[
                {"id":"request","type":"userMessage","content":[{"type":"text","text":"Count files."}]},
                {"id":"reply","type":"agentMessage","text":text,"completedAtMs":123},
                compact
            ]}
        ]}})
    };
    let done = history("Two files.");
    let stale = history("Older.");
    play.take(&done);
    play.take(&stale);
    codex_note(&mut play, "item/agentMessage/delta", delta("files."));
    assert_eq!(play.people(), ["Count files."]);
    assert_eq!(play.answers(), ["Two files."]);
    assert_eq!(play.view.items[1].id, row);
    assert_eq!(play.view.items.len(), 3);
    assert_eq!(play.view.state, ChatState::Working);
}

#[test]
fn codex_joining_in_a_reply_receives_the_rest_and_the_completed_commands_in_order() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let reply = |text| json!({"id":"a","type":"agentMessage","text":text});
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[{
        "id":"work","status":"inProgress","items":[
            {"id":"run","type":"commandExecution","command":"ls","status":"inProgress"},
            reply("Two ")
        ]
    }]}}));
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"turnId":"work","itemId":"a","delta":"files"}),
    );
    assert_eq!(play.answers(), ["Two files"]);
    let row = play.view.items.last().unwrap().id.clone();
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{
            "id":"work","status":"completed","items":[
                {"id":"run","type":"commandExecution","command":"ls","status":"completed","aggregatedOutput":"a b"},
                {"id":"check","type":"commandExecution","command":"pwd","status":"completed"},
                reply("Two files.")
            ]
        }}),
    );
    assert_eq!(play.answers(), ["Two files."]);
    assert_eq!(play.view.items[2].id, row);
    assert_eq!(play.tools().len(), 2);
    assert!(
        play.tools()
            .iter()
            .all(|tool| tool.state == ToolState::Done)
    );
    assert!(
        matches!(&play.tools()[0].detail, Some(ToolDetail::Command {output,..}) if output == "a b")
    );
    assert_eq!(play.ends(), [TurnEnd::Done]);
}

#[test]
fn codex_offers_only_a_completed_proposal_from_the_still_active_history_turn() {
    for active in [true, false] {
        let mut play = Play::codex(&[], &[]);
        let thread = play.agent.conversation().unwrap().to_owned();
        play.take(&json!({"k":"reply","tag":format!("follow:{thread}"),"r":{
            "thread":{"status":{"type":"active"}},"collaborationMode":{"mode":"plan"}
        }}));
        let plan = json!({"id":"p","type":"plan","text":"Check the files."});
        let items = if active { vec![plan] } else { vec![] };
        let tag = format!("history:{}", play.chat.destination());
        play.take(&json!({"k":"reply","tag":tag,"r":{"data":[
            {"id":"now","status":"inProgress","items":items},
            {"id":"past","status":"completed","items":[{"id":"old","type":"plan","text":"Superseded."}]}
        ]}}));
        assert!(play.view.asks.is_empty());
        codex_note(
            &mut play,
            "turn/completed",
            json!({"turn":{"id":"now","status":"completed","items":[]}}),
        );
        assert_eq!(play.view.asks.len(), usize::from(active));
        if active {
            assert!(
                matches!(&play.view.asks[0].body, AskBody::Plan {text,..} if text == "Check the files.")
            );
        }
    }
}

#[test]
fn codex_joining_mid_plan_keeps_one_proposal_and_only_approves_the_complete_text() {
    for final_in_turn in [false, true] {
        let mut play = Play::codex(&[], &[]);
        let thread = play.agent.conversation().unwrap().to_owned();
        play.take(&json!({"k":"reply","tag":format!("follow:{thread}"),"r":{
            "thread":{"status":{"type":"active"}},"collaborationMode":{"mode":"plan"}
        }}));
        assert_eq!(play.view.state, ChatState::Working);
        let delta = |text| json!({"turnId":"now","itemId":"p","delta":text});
        codex_note(&mut play, "item/plan/delta", delta("Check "));
        assert_eq!(play.view.now, None);
        codex_note(
            &mut play,
            "error",
            json!({"turnId":"now","willRetry":true,"error":{"message":"retry"}}),
        );
        assert_eq!(play.view.now, Some(ChatNow::Retrying));
        codex_note(&mut play, "item/plan/delta", delta("files"));
        assert_eq!(play.view.now, None);
        assert_eq!(play.tools().len(), 1);
        assert!(
            matches!(&play.tools()[0].detail, Some(ToolDetail::Plan {text}) if text == "Check files")
        );
        assert!(play.view.asks.is_empty());
        let shown = play.view.items[0].id.clone();
        let final_plan = json!({"type":"plan","id":"p","text":"Check and test the files."});
        let items = if final_in_turn {
            vec![final_plan]
        } else {
            codex_note(
                &mut play,
                "item/completed",
                json!({"turnId":"now","item":final_plan}),
            );
            Vec::new()
        };
        codex_note(
            &mut play,
            "turn/completed",
            json!({"turn":{"id":"now","status":"completed","items":items}}),
        );
        assert_eq!(play.tools().len(), 1);
        assert_eq!(play.view.items[0].id, shown);
        assert!(
            matches!(&play.view.asks[0].body, AskBody::Plan {text,..} if text == "Check and test the files.")
        );
        let finished = play.view.clone();
        codex_note(&mut play, "item/plan/delta", delta("stale"));
        codex_note(
            &mut play,
            "item/completed",
            json!({"turnId":"now","item":{"type":"plan","id":"p","text":"stale"}}),
        );
        assert_eq!(play.view, finished);
    }
}

#[test]
fn codex_old_progress_cannot_replace_new_tasks_or_restart_thinking() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"new"}}));
    let update = |id| json!({"turnId":id,"plan":[{"step":id,"status":"inProgress"}]});
    codex_note(&mut play, "turn/plan/updated", update("new"));
    assert_eq!(play.view.tasks[0].text, "new");
    let current = play.view.clone();
    codex_note(&mut play, "turn/plan/updated", update("old"));
    codex_note(
        &mut play,
        "item/reasoning/summaryTextDelta",
        json!({"turnId":"old","itemId":"r","delta":"Earlier."}),
    );
    assert_eq!(play.view, current);
}

#[test]
fn codex_restores_the_visible_prefix_without_replacing_a_live_reply() {
    let first =
        json!({"type":"agentMessage","id":"intro","phase":"commentary","text":"Let me check."});
    let middle = json!({"type":"agentMessage","id":"progress","phase":"partial_answer","text":"One result."});
    let last =
        json!({"type":"agentMessage","id":"final","phase":"final_answer","text":"Both are ready."});
    for history_first in [false, true] {
        let mut play = Play::codex(&[], &[]);
        let tag = format!("history:{}", play.chat.destination());
        let history = json!({"k":"reply","tag":tag,"r":{"data":[
            {"id":"work","status":"inProgress","items":[first,
                {"type":"commandExecution","id":"a","command":"printf a","status":"completed"},
                {"type":"commandExecution","id":"b","command":"printf b","status":"completed"}
            ]},
            {"id":"before","status":"completed","items":[{"type":"agentMessage","id":"before","text":"Earlier."}]}
        ]}});
        codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
        if history_first {
            play.take(&history);
        }
        codex_note(
            &mut play,
            "item/started",
            json!({"turnId":"work","item":{"id":"progress","type":"agentMessage","text":""}}),
        );
        codex_note(
            &mut play,
            "item/agentMessage/delta",
            json!({"turnId":"work","itemId":"progress","delta":"One "}),
        );
        let live = play.view.items.last().unwrap().id.clone();
        if !history_first {
            play.take(&history);
        }
        assert_eq!(play.answers(), ["Earlier.", "Let me check.", "One "]);
        assert_eq!(play.tools().len(), 2);
        assert_eq!(play.ends(), [TurnEnd::Done]);
        assert_eq!(play.view.state, ChatState::Working);
        assert_eq!(play.view.items.last().unwrap().id, live);
        codex_note(
            &mut play,
            "item/completed",
            json!({"turnId":"work","item":middle}),
        );
        let close = json!({"turn":{"id":"work","status":"completed","items":[last]}});
        codex_note(&mut play, "turn/completed", close.clone());
        codex_note(&mut play, "turn/completed", close);
        assert_eq!(
            play.answers(),
            [
                "Earlier.",
                "Let me check.",
                "One result.",
                "Both are ready."
            ]
        );
        assert_eq!(play.ends(), [TurnEnd::Done, TurnEnd::Done]);
        assert_eq!(play.view.state, ChatState::Idle);
    }
}

#[test]
fn codex_native_commands_use_the_active_thread_and_never_repeat_after_link_loss() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    play.more(r#"{"prompt":"/rename Two words"}"#, &[]);
    let rename = play.calls.last().unwrap().clone();
    assert_eq!(rename["m"], "thread/name/set");
    assert_eq!(rename["p"], json!({"threadId":thread, "name":"Two words"}));
    play.take(&json!({"k":"reply","tag":rename["tag"],"r":{}}));
    assert!(play.view.queued.is_empty());
    assert_eq!(play.people(), ["/rename Two words"]);
    play.more(r#"{"prompt":"/review --base main"}"#, &[]);
    let review = play.calls.last().unwrap().clone();
    assert_eq!(review["m"], "review/start");
    assert_eq!(
        review["p"],
        json!({"threadId":thread,"delivery":"inline","target":{"type":"baseBranch","branch":"main"}})
    );
    play.agent.lost(&mut play.chat);
    play.take(&json!({"k":"hello","agent":"codex"}));
    open_thread(&mut play, &thread);
    play.take(
        &json!({"k":"reply","tag":review["tag"],"r":{"turn":{"id":"old","status":"inProgress"}}}),
    );
    assert!(play.view.queued[0].refused.is_some());
    assert!(
        play.agent
            .commands(&mut play.chat)
            .iter()
            .all(|call| call["m"] != "review/start")
    );
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn a_codex_review_can_start_before_its_receipt_and_literal_instructions_stay_text() {
    let mut play = Play::codex(&[], &[]);
    play.more(r#"{"prompt":"/review"}"#, &[]);
    let review = play.calls.last().unwrap().clone();
    assert_eq!(review["p"]["target"]["type"], "uncommittedChanges");
    let turn = json!({"id":"review","status":"inProgress"});
    codex_note(&mut play, "turn/started", json!({"turn":turn}));
    codex_note(
        &mut play,
        "item/started",
        json!({"turnId":"review","item":{
            "type":"userMessage", "id":"r1", "content":[{"type":"text","text":"Review changes"}]
        }}),
    );
    play.take(&json!({"k":"reply","tag":review["tag"],"r":{"turn":turn}}));
    assert_eq!(play.people(), ["Review changes"]);
    assert!(play.view.queued.is_empty());
    play.stop();
    assert!(calls(&play, "turn/interrupt").is_empty());
    codex_note(
        &mut play,
        "turn/started",
        json!({"turn":{"id":"worker","rootTurnId":"review","status":"inProgress"}}),
    );
    assert_eq!(
        play.agent.commands(&mut play.chat)[0]["p"]["turnId"],
        "worker"
    );
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"review","status":"completed"}}),
    );
    play.chat
        .queue_prompt("/rename not a command", None)
        .unwrap();
    let sent = play.agent.commands(&mut play.chat);
    assert_eq!(sent[0]["m"], "turn/start");
    assert_eq!(sent[0]["p"]["input"][0]["text"], "/rename not a command");
}

#[test]
fn codex_queries_exclude_other_folders_and_late_replies_after_a_switch() {
    let mut play = Play::codex(&[], &[]);
    play.more(r#"{"prompt":"/skills"}"#, &[]);
    let request = play.calls.last().unwrap().clone();
    assert_eq!(request["m"], "skills/list");
    assert_eq!(request["p"]["cwds"], json!(["/home/sam/shop"]));
    play.take(&json!({"k":"reply","tag":request["tag"],"r":{"data":[
        {"cwd":"/home/sam/shop","skills":[{"name":"visible","enabled":true},{"name":"hidden","enabled":false}]},
        {"cwd":"/elsewhere","skills":[{"name":"other","enabled":true}]}
    ]}}));
    assert_eq!(play.answers(), ["`$visible`"]);
    play.more(r#"{"prompt":"/goal"}"#, &[]);
    let goal = play.calls.last().unwrap().clone();
    assert_eq!(goal["m"], "thread/goal/get");
    open_thread(&mut play, "second");
    play.take(&json!({"k":"reply","tag":goal["tag"],"r":{"goal":{"objective":"old goal","status":"active"}}}));
    assert!(play.answers().is_empty());
}

#[test]
fn codex_waits_for_plan_metadata_then_moves_past_unavailable_commands() {
    let mut play = Play::new(Box::new(Codex::default()));
    play.take(&json!({"k":"hello","agent":"codex"}));
    open_thread(&mut play, "current");
    play.chat.queue("/plan Draft".to_owned(), None, Vec::new());
    play.chat.queue("/skills".to_owned(), None, Vec::new());
    play.chat.queue("Next".to_owned(), None, Vec::new());
    assert!(
        play.agent
            .commands(&mut play.chat)
            .iter()
            .all(|call| call["m"] != "turn/start")
    );
    play.take(&json!({"k":"reply","tag":"modes","r":{"data":[]}}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    play.take(&json!({"k":"reply","tag":"follow:current","e":{"message":"Not available"}}));
    let calls = play.agent.commands(&mut play.chat);
    play.follow();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["p"]["input"][0]["text"], "Next");
    assert_eq!(play.view.queued[0].text, "/plan Draft");
    assert!(play.view.queued[0].refused.is_some());
    assert!(play.view.queued[1].terminal);
}

#[test]
fn entering_a_new_message_does_not_retry_a_rejected_plan_or_command() {
    for mut play in [Play::codex(&[], &[]), Play::copilot("", &[])] {
        let codex = play.agent.name() == Codex::NAME;
        let line = if codex { "/plan" } else { "/compact" };
        play.chat.queue(line.to_owned(), None, Vec::new());
        let sent = play.agent.commands(&mut play.chat);
        if codex {
            assert_eq!(sent[0]["m"], "thread/settings/update");
            play.take(&json!({"k":"reply","tag":sent[0]["tag"],"e":{"message":"Rejected"}}));
        } else {
            assert_eq!(sent[0]["do"], "command");
            play.take(&json!({"k":"did","n":sent[0]["n"],"error":"Rejected"}));
        }
        assert_eq!(play.view.queued[0].refused.as_deref(), Some("Rejected"));
        play.chat.queue("Next".to_owned(), None, Vec::new());
        play.agent.retry();
        let next = play.agent.commands(&mut play.chat);
        let text = if codex {
            &next[0]["p"]["input"][0]["text"]
        } else {
            &next[0]["text"]
        };
        assert_eq!(text, "Next");
    }
}

#[test]
fn codex_recovers_a_first_review_after_local_replies_and_stops_its_worker() {
    let mut play = Play::codex(&[], &[]);
    let thread = play.agent.conversation().unwrap().to_owned();
    play.more(r#"{"prompt":"/goal"}"#, &[]);
    let goal = play.calls.last().unwrap()["tag"].clone();
    play.take(&json!({"k":"reply","tag":goal,"r":{"goal":null}}));
    play.more(r#"{"prompt":"/compact"}"#, &[]);
    let compact = play.calls.last().unwrap()["tag"].clone();
    play.take(&json!({"k":"reply","tag":compact,"r":{}}));
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{"id":"compacted","type":"contextCompaction"}}),
    );
    let compacted = play.view.items.last().unwrap().id.clone();
    play.more(r#"{"prompt":"/review"}"#, &[]);
    let review = play.calls.last().unwrap()["tag"].clone();
    play.take(&json!({"k":"reply","tag":review,"r":{
        "reviewThreadId":thread,"turn":{"id":"review","rootTurnId":null,"status":"inProgress"}
    }}));
    codex_note(
        &mut play,
        "thread/status/changed",
        json!({"status":{"type":"active"}}),
    );
    play.take(&json!({"k":"reply","tag":format!("follow:{thread}"),"r":{}}));
    let page = json!({"k":"reply","tag":format!("history:{}", play.chat.destination()),"r":{"data":[
        {"id":"worker","rootTurnId":"review","status":"inProgress","items":[
            {"id":"request","type":"userMessage","content":[{"type":"text","text":"Review this."}]}
        ]},
        {"id":"old","status":"completed","items":[{"id":"first","type":"agentMessage","text":"Earlier."}]}
    ]}});
    play.take(&page);
    play.take(&page);
    assert_eq!(play.people(), ["/goal", "/compact", "Review this."]);
    assert_eq!(play.view.items[5].id, compacted);
    play.stop();
    assert_eq!(play.calls.last().unwrap()["p"]["turnId"], "worker");
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"review","status":"interrupted"}}),
    );
    assert_eq!(play.view.state, ChatState::Idle);
    assert_eq!(play.ends(), [TurnEnd::Done, TurnEnd::Stopped]);
}

#[test]
fn codex_finds_the_review_worker_past_an_active_root_and_stale_history() {
    for joining in [false, true] {
        let mut play = Play::codex(&[], &[]);
        let root = json!({"id":"root","status":"inProgress","items":[
            {"id":"entered","type":"enteredReviewMode","review":"Check changes."}
        ]});
        if !joining {
            play.more(r#"{"prompt":"/review"}"#, &[]);
            let tag = play.calls.last().unwrap()["tag"].clone();
            play.take(&json!({"k":"reply","tag":tag,"r":{"turn":root}}));
            play.stop();
        }
        let page = json!({"k":"reply","tag":format!("history:{}", play.chat.destination()),"r":{"data":[
            {"id":"worker","rootTurnId":"root","status":"inProgress","items":[
                {"id":"request","type":"userMessage","content":[{"type":"text","text":"Review this."}]}
            ]},
            root,
            {"id":"stale","status":"inProgress","items":[{"id":"old","type":"agentMessage","text":"Stale."}]}
        ]}});
        play.take(&page);
        play.take(&page);
        play.calls.extend(play.agent.commands(&mut play.chat));
        if joining {
            play.stop();
        }
        let interrupts = calls(&play, "turn/interrupt");
        assert_eq!(interrupts.len(), 1);
        assert_eq!(interrupts[0]["p"]["turnId"], "worker");
        assert_eq!(play.people(), ["Review this."]);
        assert!(play.answers().is_empty());
        codex_note(
            &mut play,
            "turn/completed",
            json!({"turn":{"id":"root","status":"interrupted"}}),
        );
        play.take(&page);
        assert_eq!(play.view.state, ChatState::Idle);
        assert_eq!(play.ends(), [TurnEnd::Stopped]);
    }
}

#[test]
fn codex_root_events_do_not_replace_the_interruptible_review_worker() {
    let mut play = Play::codex(&[], &[]);
    play.more(r#"{"prompt":"/review"}"#, &[]);
    let review = play.calls.last().unwrap()["tag"].clone();
    play.take(
        &json!({"k":"reply","tag":review,"r":{"turn":{"id":"review","status":"inProgress"}}}),
    );
    codex_note(
        &mut play,
        "item/started",
        json!({"turnId":"review","item":{
            "id":"enter","type":"enteredReviewMode","review":"current changes"
        }}),
    );
    codex_note(
        &mut play,
        "turn/started",
        json!({"turn":{
            "id":"worker","rootTurnId":"review","status":"inProgress"
        }}),
    );
    let prompt = json!({"turnId":"review","item":{
        "id":"request","type":"userMessage","content":[{"type":"text","text":"Review this."}]
    }});
    codex_note(&mut play, "item/started", prompt.clone());
    codex_note(&mut play, "item/completed", prompt);
    codex_note(
        &mut play,
        "error",
        json!({"turnId":"review","willRetry":true}),
    );
    assert_eq!(play.people(), ["Review this."]);
    assert_eq!(play.view.now, Some(ChatNow::Retrying));
    play.stop();
    assert_eq!(play.calls.last().unwrap()["p"]["turnId"], "worker");
}

#[test]
fn an_early_stop_waits_for_the_matching_review_worker_and_reports_a_refusal() {
    let mut play = Play::codex(&[], &[]);
    play.more(r#"{"prompt":"/review"}"#, &[]);
    let review = play.calls.last().unwrap()["tag"].clone();
    play.take(&json!({"k":"reply","tag":review,"r":{"turn":{"id":"root","status":"inProgress"}}}));
    play.stop();
    assert!(calls(&play, "turn/interrupt").is_empty());
    codex_note(
        &mut play,
        "turn/started",
        json!({"turn":{"id":"root","rootTurnId":null,"status":"inProgress"}}),
    );
    let tag = format!("history:{}", play.chat.destination());
    let worker = |id, root| json!({"id":id,"rootTurnId":root,"status":"inProgress","items":[]});
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[worker("other","older")]}}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    codex_note(
        &mut play,
        "turn/started",
        json!({"turn":worker("current","root")}),
    );
    let stop = play.agent.commands(&mut play.chat);
    assert_eq!(stop.len(), 1);
    assert_eq!(stop[0]["p"]["turnId"], "current");
    play.take(&json!({"k":"reply","tag":stop[0]["tag"],"e":{"message":"Interrupt refused"}}));
    assert!(matches!(&play.view.items.last().unwrap().body,
        ChatBody::Note { note: ChatNote::Failed {error,..} } if error == "Interrupt refused"));
    assert_eq!(play.view.state, ChatState::Working);
    assert!(play.agent.commands(&mut play.chat).is_empty());
}

#[test]
fn codex_review_uses_the_active_turn_for_stop_and_the_review_for_completion() {
    let start = json!({"id":"worker","rootTurnId":"review","status":"inProgress","items":[]});
    let enter = json!({"id":"enter","type":"enteredReviewMode","review":"Check the patch."});
    let exit = json!({"id":"exit","type":"exitedReviewMode","review":"Reviewer output."});
    for from_history in [false, true] {
        for interrupted in [false, true] {
            let mut play = Play::codex(&[], &[]);
            if from_history {
                let tag = format!("history:{}", play.chat.destination());
                play.take(&json!({"k":"reply","tag":tag,"r":{"data":[start]}}));
            } else {
                codex_note(
                    &mut play,
                    "item/started",
                    json!({"turnId":"review","item":enter}),
                );
                codex_note(&mut play, "turn/started", json!({"turn":start}));
            }
            assert_eq!(play.view.state, ChatState::Working);
            if interrupted {
                play.stop();
                let stop = play.calls.last().unwrap();
                assert_eq!(stop["m"], "turn/interrupt");
                assert_eq!(stop["p"]["turnId"], "worker");
            }
            let (status, expected, text) = if interrupted {
                ("interrupted", TurnEnd::Stopped, "Review was interrupted.")
            } else {
                ("completed", TurnEnd::Done, "Reviewer output.")
            };
            let answer = json!({"id":"result","type":"agentMessage","text":text});
            if from_history || interrupted {
                codex_note(
                    &mut play,
                    "item/completed",
                    json!({"turnId":"review","item":exit}),
                );
            }
            codex_note(
                &mut play,
                "item/completed",
                json!({"turnId":"review","item":answer}),
            );
            let finish = json!({"turn":{"id":"review","status":status,"items":[answer]}});
            codex_note(&mut play, "turn/completed", finish.clone());
            codex_note(&mut play, "turn/completed", finish);
            assert_eq!(play.view.state, ChatState::Idle);
            assert_eq!(play.ends(), [expected]);
            assert_eq!(play.answers(), [text]);
        }
    }
}

#[test]
fn codex_reopens_an_inline_review_without_an_extra_interruption() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let history = json!({"k":"reply","tag":tag,"r":{"data":[
        {"id":"review","status":"completed","items":[
            {"type":"enteredReviewMode","id":"enter","review":"Check this."},
            {"type":"exitedReviewMode","id":"exit","review":"One change."},
            {"type":"agentMessage","id":"result","text":"One change."}
        ]},
        {"id":"worker","rootTurnId":"review","status":"interrupted","items":[
            {"type":"userMessage","id":"prompt","content":[{"type":"text","text":"Check this."}]}
        ]},
        {"id":"stopped","rootTurnId":"unrelated","status":"interrupted","items":[]}
    ]}});
    play.take(&history);
    assert_eq!(play.ends(), [TurnEnd::Stopped, TurnEnd::Done]);
    assert_eq!(play.answers(), ["One change."]);
    assert!(transcript(&play.view, &[]).unwrap().contains("Check this."));
}

#[test]
fn codex_does_not_end_an_ordinary_child_turn_when_its_root_finishes() {
    let mut play = Play::codex(&[], &[]);
    codex_note(
        &mut play,
        "turn/started",
        json!({"turn":{"id":"worker","rootTurnId":"parent"}}),
    );
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"parent","status":"completed","items":[]}}),
    );
    assert_eq!(play.view.state, ChatState::Working);
    assert!(play.ends().is_empty());
}

#[test]
fn codex_waits_and_retries_only_change_the_current_status() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
    let sleep = |id| json!({"turnId":"work","item":{"id":id,"type":"sleep","durationMs":30000}});
    let retry = |turn, retry| json!({"turnId":turn,"willRetry":retry,"error":{"message":"temporary trouble"}});
    let before = play.view.items.clone();
    codex_note(&mut play, "item/started", sleep("one"));
    assert_eq!(play.view.now, Some(ChatNow::Waiting));
    codex_note(&mut play, "item/completed", sleep("older"));
    assert_eq!(play.view.now, Some(ChatNow::Waiting));
    codex_note(&mut play, "item/completed", sleep("one"));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    codex_note(&mut play, "error", retry("old", true));
    codex_note(&mut play, "error", retry("work", false));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    codex_note(&mut play, "error", retry("work", true));
    assert_eq!(play.view.now, Some(ChatNow::Retrying));
    let revision = play.view.revision;
    codex_note(&mut play, "error", retry("work", true));
    assert_eq!(play.view.revision, revision);
    assert_eq!(play.view.items, before);
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"turnId":"work","itemId":"reply","delta":"Here"}),
    );
    assert_eq!(play.view.now, None);
    codex_note(&mut play, "item/completed", sleep("one"));
    assert_eq!(play.view.now, None);
    codex_note(&mut play, "item/started", sleep("two"));
    assert_eq!(play.view.now, Some(ChatNow::Waiting));
    assert_eq!(play.answers(), ["Here"]);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"work","status":"interrupted"}}),
    );
    assert_eq!(play.view.now, None);
    assert_eq!(play.view.state, ChatState::Idle);
    assert_eq!(play.answers(), ["Here"]);
    assert!(play.tools().is_empty());
}

#[test]
fn codex_can_stop_the_turn_that_was_already_streaming_when_chat_joined() {
    for stream in [
        "item/agentMessage/delta",
        "item/reasoning/summaryTextDelta",
        "item/plan/delta",
    ] {
        let mut play = Play::codex(&[], &[]);
        codex_note(
            &mut play,
            "thread/status/changed",
            json!({"status":{"type":"active"}}),
        );
        let delta = |turn| json!({"turnId":turn,"itemId":"part","delta":"Draft"});
        codex_note(&mut play, "item/commandExecution/outputDelta", delta("old"));
        codex_note(&mut play, stream, delta("live"));
        let current = play.view.clone();
        assert_eq!(current.now, None);
        codex_note(
            &mut play,
            "turn/completed",
            json!({"turn":{"id":"old","status":"interrupted"}}),
        );
        assert_eq!(play.view, current);
        let Stop::Command(stop) = play.agent.stop(&mut play.chat) else {
            panic!("the active turn must be interruptible after joining {stream}");
        };
        assert_eq!(stop["m"], "turn/interrupt");
        assert_eq!(stop["p"]["turnId"], "live");
    }
}

#[test]
fn codex_can_join_during_a_wait_and_recover_with_only_a_completed_public_message() {
    let mut play = Play::codex(&[], &[]);
    let wait = json!({"turnId":"work","item":{"type":"sleep","id":"pause","durationMs":1000}});
    codex_note(&mut play, "item/started", wait);
    assert_eq!(play.view.now, Some(ChatNow::Waiting));
    let question = json!({"turnId":"work","item":{
        "type":"agentMessage","id":"q","delivery":"async",
        "text":"Which format?\n- Text\n- PDF",
        "questions":[{"title":"Which format?","options":["Text","PDF"]}]
    }});
    codex_note(&mut play, "item/completed", question.clone());
    codex_note(&mut play, "item/completed", question);
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    assert_eq!(play.answers(), ["Which format?\n- Text\n- PDF"]);
    assert!(play.view.asks.is_empty());
    play.take(&json!({"k":"end"}));
    assert_eq!(play.view.state, ChatState::Away);
    assert_eq!(play.view.now, None);
}

#[test]
fn codex_only_publishes_reply_rows_with_content() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
    let empty = json!({"turnId":"work","item":{"type":"agentMessage","id":"reply","text":""}});
    let delta = json!({"turnId":"work","itemId":"reply","delta":"Draft"});
    let revision = play.view.revision;
    codex_note(&mut play, "item/started", empty.clone());
    assert_eq!(play.view.revision, revision);
    codex_note(&mut play, "item/agentMessage/delta", delta.clone());
    assert_eq!(play.answers(), ["Draft"]);
    codex_note(&mut play, "item/completed", empty.clone());
    assert!(play.answers().is_empty());
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    codex_note(&mut play, "item/agentMessage/delta", delta);
    assert!(play.answers().is_empty());

    let mut other = empty;
    other["item"]["id"] = json!("next");
    codex_note(&mut play, "item/started", other);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"work","status":"interrupted"}}),
    );
    assert!(play.answers().is_empty());
    assert_eq!(play.ends(), [TurnEnd::Stopped]);
}

#[test]
fn codex_recovers_a_missing_start_and_ignores_late_deltas_and_hidden_answers() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
    let delta = json!({"itemId":"first","turnId":"work","delta":"Checking."});
    codex_note(&mut play, "item/agentMessage/delta", delta.clone());
    assert_eq!(play.answers(), ["Checking."]);
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{"type":"agentMessage","id":"first"}}),
    );
    codex_note(&mut play, "item/agentMessage/delta", delta);
    assert_eq!(play.answers(), ["Checking."]);
    for mode in ["hide", "block"] {
        let hidden = json!({"id":mode,"type":"agentMessage","text":"Hidden.",
            "moderation":{"moderated":true,"display":{"version":1,"mode":mode}}});
        codex_note(
            &mut play,
            "item/started",
            json!({"item":hidden,"turnId":"work"}),
        );
        codex_note(
            &mut play,
            "item/agentMessage/delta",
            json!({"itemId":mode,"turnId":"work","delta":"Hidden."}),
        );
        assert_eq!(play.answers(), ["Checking."]);
        codex_note(&mut play, "item/completed", json!({"item":hidden}));
    }
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"work","status":"interrupted","items":[]}}),
    );
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"itemId":"late","turnId":"work","delta":"Late."}),
    );
    assert_eq!(play.answers(), ["Checking."]);
    assert_eq!(play.ends(), [TurnEnd::Stopped]);
}

#[test]
fn codex_active_history_keeps_the_turn_controllable_and_the_live_suffix_bounded() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let items = (0..=MOST_DIALOGUE)
        .map(|index| {
            json!({
                "id":format!("item-{index}"), "type":"agentMessage", "text":index.to_string()
            })
        })
        .collect::<Vec<_>>();
    let history = json!({"k":"reply","tag":tag,"r":{"data":[
        {"id":"working","status":"inProgress","items":items}
    ]}});
    play.take(&history);
    assert_eq!(play.view.state, ChatState::Working);
    assert_eq!(play.view.items.len(), MOST_DIALOGUE);
    assert_eq!(play.answers()[0], "1");
    codex_note(
        &mut play,
        "item/agentMessage/delta",
        json!({"itemId":"next","turnId":"working","delta":"Live."}),
    );
    assert_eq!(play.answers().last(), Some(&"Live."));
    let recent = json!({"k":"reply","tag":tag,"r":{"data":[
        {"id":"working","status":"inProgress","items":[
            items.last().unwrap(),
            {"id":"missed","type":"agentMessage","text":"Checking."},
            {"id":"next","type":"agentMessage","text":"Live."}
        ]}
    ]}});
    play.take(&recent);
    play.take(&recent);
    assert_eq!(play.view.items.len(), MOST_DIALOGUE);
    assert!(play.answers().ends_with(&["Checking.", "Live."]));
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"working","status":"interrupted","items":[]}}),
    );
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[
        history["r"]["data"][0], {"id":"stale","status":"inProgress","items":[]}
    ]}}));
    assert_eq!(play.view.state, ChatState::Idle);
    assert_eq!(play.view.items.len(), MOST_DIALOGUE);
    assert_eq!(play.answers().last(), Some(&"Live."));
    assert_eq!(play.ends(), [TurnEnd::Stopped]);
}

#[test]
fn codex_does_not_replay_a_command_or_finalize_a_newer_turn_from_old_history() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let command =
        json!({"id":"cmd","type":"commandExecution","command":"printf one","status":"inProgress"});
    codex_note(
        &mut play,
        "item/started",
        json!({"turnId":"now","item":command}),
    );
    let tool = play.view.items[0].id.clone();
    let history = json!({"k":"reply","tag":tag,"r":{"data":[
        {"id":"now","status":"inProgress","items":[
            {"id":"early","type":"agentMessage","text":"Checking."},command
        ]}
    ]}});
    play.take(&history);
    play.take(&history);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"before","status":"completed","items":[]}}),
    );
    assert_eq!(play.view.state, ChatState::Working);
    assert_eq!(play.answers(), ["Checking."]);
    assert_eq!(play.view.items[1].id, tool);
    assert_eq!(play.tools().len(), 1);
    assert_eq!(play.tools()[0].state, ToolState::Running);
    codex_note(
        &mut play,
        "item/completed",
        json!({"turnId":"now","item":{
            "id":"cmd","type":"commandExecution","command":"printf one","status":"completed"
        }}),
    );
    assert_eq!(play.tools()[0].state, ToolState::Done);
}

#[test]
fn codex_only_projects_summary_parts_in_both_live_updates_and_history() {
    let mut play = Play::codex(&[], &[]);
    let mut item =
        json!({"id":"r","type":"reasoning","summary":[],"content":["private reasoning"]});
    codex_note(&mut play, "item/started", json!({"item": item}));
    codex_note(
        &mut play,
        "item/reasoning/textDelta",
        json!({"itemId":"r","delta":"private reasoning"}),
    );
    assert!(play.view.items.is_empty());
    for (index, delta) in [(0, "One "), (0, "part."), (1, "Another.")] {
        codex_note(
            &mut play,
            "item/reasoning/summaryTextDelta",
            json!({"itemId":"r","summaryIndex":index,"delta":delta}),
        );
    }
    assert!(
        matches!(&play.view.items[0].body, ChatBody::Reasoning { text, live: true } if text == "One part.\n\nAnother.")
    );
    item["summary"] = json!(["One part.", format!("Another.{}", "é".repeat(MOST_TEXT))]);
    codex_note(&mut play, "item/completed", json!({"item":item}));
    let turn = json!({"status":"completed","items":[item,{"type":"reasoning","id":"opaque","content":["private reasoning"]}]});
    codex_note(&mut play, "turn/completed", json!({"turn":turn}));
    let [thought, _] = play.view.items.as_slice() else {
        panic!("one summary and the turn end")
    };
    assert!(
        matches!(&thought.body, ChatBody::Reasoning { text, live: false } if text.len() <= MOST_TEXT && text.starts_with("One part.\n\nAnother.é"))
    );
    assert_eq!(transcript(&play.view, &[]), None);

    let mut replay = Play::codex(&[], &[]);
    let tag = format!("history:{}", replay.chat.destination());
    replay.take(&json!({"k":"reply","tag":tag,"r":{"data":[turn]}}));
    assert_eq!(replay.view.items, play.view.items);
}

#[test]
fn codex_projects_only_readable_mcp_fields_and_explicit_web_results() {
    let mut play = Play::codex(&[], &[]);
    let item = json!({"type":"mcpToolCall","id":"m","server":"docs","tool":"find","status":"completed",
        "arguments":{"query":"fonts","headers":{"Authorization":"private"},"_meta":{"token":"private"}},
        "durationMs":243,"error":null,
        "result":{"content":[{"type":"text","text":"One public result."},{"type":"text","text":"private","annotations":{"audience":["assistant"]}},
            {"type":"text","text":"{\"access_token\":\"private\"}"},{"type":"resource","resource":{"blob":"private"}}],
            "structuredContent":{"name":"private"},"_meta":{"token":"private"}}});
    codex_note(&mut play, "item/completed", json!({"item":item}));
    let web = json!({"type":"webSearch","id":"web","query":"https://not-a-source.test","results":[
        {"title":"Fonts","url":"https://docs.example/fonts"},{"title":"duplicate","url":"https://docs.example/fonts"},
        {"url":"javascript:private"},{"url":"file:///private"},{"url":"http://127.0.0.1/private"},{"url":"https://person:private@docs.example"},
        {"url":"https://docs.example/?access_token=private"},{"url":"https://docs.example/#token=private"}]});
    codex_note(
        &mut play,
        "item/started",
        json!({"item":{"type":"webSearch","id":"web","query":""}}),
    );
    for _ in 0..2 {
        codex_note(&mut play, "item/completed", json!({"item":web}));
    }
    assert_eq!(play.tools()[1].target, "https://not-a-source.test");
    assert!(
        matches!(&play.tools()[0].detail, Some(ToolDetail::Mcp { server, tool, input, output, error, ms:Some(243) })
        if server == "docs" && tool == "find" && input == "query: fonts" && output == "One public result." && error.is_empty())
    );
    let [_, _, source] = play.view.items.as_slice() else {
        panic!("one source item")
    };
    assert!(
        matches!(&source.body, ChatBody::Sources { sources } if sources == &[ChatSource { label:"Fonts".into(), url:"https://docs.example/fonts".into() }])
    );
    assert!(
        !serde_json::to_string(&play.view)
            .unwrap()
            .contains("private")
    );
}

#[test]
fn codex_keeps_delegated_work_current_across_history_and_live_activity() {
    for history_first in [true, false] {
        let mut play = Play::codex(&[], &[]);
        let tag = format!("history:{}", play.chat.destination());
        let spawn = json!({"type":"collabAgentToolCall","id":"s","tool":"spawnAgent","status":"completed",
            "model":"small","receiverThreadIds":["agent"],"agentsStates":{"agent":{"status":"running"}}});
        let history = json!({"k":"reply","tag":tag,"r":{"data":[
            {"id":"work","status":"inProgress","items":[spawn]}
        ]}});
        let activity = |id, kind| {
            json!({"turnId":"work","item":{
                "type":"subAgentActivity","id":id,"kind":kind,"agentThreadId":"agent","agentPath":"/root/research"
            }})
        };
        codex_note(&mut play, "turn/started", json!({"turn":{"id":"work"}}));
        if history_first {
            play.take(&history);
        }
        codex_note(
            &mut play,
            "item/agentMessage/delta",
            json!({"turnId":"work","itemId":"reply","delta":"One "}),
        );
        codex_note(&mut play, "item/completed", activity("end", "completed"));
        if !history_first {
            play.take(&history);
        }
        codex_note(
            &mut play,
            "item/agentMessage/delta",
            json!({"turnId":"work","itemId":"reply","delta":"answer."}),
        );
        let child = |play: &Play| {
            let tools = play.tools();
            assert_eq!(tools.len(), 1);
            let Some(ToolDetail::Agent { children, .. }) = &tools[0].detail else {
                panic!("delegated work")
            };
            children[0].clone()
        };
        assert_eq!(child(&play).state, ToolState::Done);
        assert!(play.view.helpers.is_empty());
        assert_eq!(child(&play).model, "small");
        assert_eq!(child(&play).name, "research");
        codex_note(&mut play, "item/completed", activity("note", "interacted"));
        assert_eq!(child(&play).state, ToolState::Done);
        codex_note(&mut play, "item/completed", activity("back", "started"));
        assert_eq!(child(&play).state, ToolState::Running);
        assert_eq!(play.view.helpers[0].name, "research");
        codex_note(&mut play, "item/completed", activity("stop", "interrupted"));
        assert_eq!(child(&play).state, ToolState::Stopped);
        assert!(play.view.helpers.is_empty());
        assert_eq!(play.answers(), ["One answer."]);
    }
}

#[test]
fn codex_counts_workers_once_across_launch_wait_and_late_completion() {
    let mut play = Play::codex(&[], &[]);
    codex_note(&mut play, "turn/started", json!({"turn":{"id":"parent"}}));
    let running = |play: &mut Play, n| {
        assert_eq!(play.chat.activity().helper_count(), n);
        assert_eq!(play.view.helpers.len(), usize::from(n));
    };
    let activity = |id, kind| {
        json!({"turnId":"parent","item":{
            "type":"subAgentActivity","id":id,"kind":kind,"agentThreadId":"first",
            "agentPath":"/root/check","model":"small"
        }})
    };
    codex_note(&mut play, "item/completed", activity("launch", "started"));
    running(&mut play, 1);
    assert_eq!(play.view.helpers[0].name, "check");
    assert_eq!(play.view.helpers[0].task, "small");
    let parent = play.agent.conversation().unwrap().to_owned();
    codex_note(
        &mut play,
        "thread/started",
        json!({"thread":{
            "id":"second", "parentThreadId":parent, "agentNickname":"review", "model":"large"
        }}),
    );
    let call = |id, op, state| {
        json!({"turnId":"parent","item":{
            "type":"collabAgentToolCall","id":id,"tool":op,"status":state,
            "receiverThreadIds":["first","second"],
            "agentsStates":{"first":{"status":"running"},"second":{"status":"running"}}
        }})
    };
    codex_note(
        &mut play,
        "item/completed",
        call("delegation", "spawnAgent", "completed"),
    );
    running(&mut play, 2);
    let initial = play.view.helpers.clone();
    assert_eq!(initial[1].name, "review");
    let at = play.changes.len();
    codex_note(
        &mut play,
        "item/started",
        call("waiting", "wait", "inProgress"),
    );
    running(&mut play, 2);
    codex_note(
        &mut play,
        "item/completed",
        call("waiting", "wait", "completed"),
    );
    running(&mut play, 2);
    codex_note(
        &mut play,
        "turn/completed",
        json!({"turn":{"id":"parent","status":"completed"}}),
    );
    running(&mut play, 2);
    assert_eq!(play.view.helpers, initial);
    assert!(
        !play.changes[at..]
            .iter()
            .any(|change| matches!(change, ChatChange::Helpers { .. }))
    );
    codex_note(&mut play, "item/completed", activity("ended", "completed"));
    running(&mut play, 1);
    assert_eq!(play.view.helpers, initial[1..]);
    play.take(&json!({"k":"end"}));
    running(&mut play, 0);
}

#[test]
fn codex_disconnect_stops_workers_even_when_their_thread_metadata_has_expired() {
    let mut play = Play::codex(&[], &[]);
    for index in 0..65 {
        codex_note(
            &mut play,
            "item/completed",
            json!({"item":{
                "type":"subAgentActivity","id":format!("launch{index}"),"kind":"started",
                "agentThreadId":format!("thread{index}"),"agentPath":format!("/root/worker{index}")
            }}),
        );
    }
    assert_eq!(play.view.helpers.len(), 65);
    play.take(&json!({"k":"end"}));
    assert!(play.view.helpers.is_empty());
    for tool in play.tools() {
        let Some(ToolDetail::Agent { children, .. }) = &tool.detail else {
            panic!("expected a delegation");
        };
        assert_eq!(children[0].state, ToolState::Stopped);
    }
}

#[test]
fn codex_tracks_standalone_agent_activity_without_extra_steps_or_false_restarts() {
    let mut play = Play::codex(&[], &[]);
    let notify = |play: &mut Play, id, kind| {
        let item = json!({"type":"subAgentActivity","id":id,"kind":kind,"agentThreadId":"task",
            "agentPath":"/root/research/check","model":"small"});
        codex_note(play, "item/started", json!({"item":item}));
        codex_note(play, "item/completed", json!({"item":item}));
    };
    let status = |play: &Play| {
        let tools = play.tools();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0].target, "research/check");
        let Some(ToolDetail::Agent { children, .. }) = &tools[0].detail else {
            panic!("helper card")
        };
        assert_eq!(children.len(), 1);
        children[0].state
    };
    notify(&mut play, "a", "started");
    assert_eq!(status(&play), ToolState::Running);
    notify(&mut play, "b", "interrupted");
    notify(&mut play, "c", "completed");
    notify(&mut play, "a", "started");
    assert_eq!(status(&play), ToolState::Stopped);
    notify(&mut play, "d", "started");
    assert_eq!(status(&play), ToolState::Running);
    notify(&mut play, "e", "completed");
    assert_eq!(status(&play), ToolState::Done);
}

#[test]
fn codex_displays_async_answers_as_text_only_for_complete_replies() {
    let reply = json!({"questionItemId":"which","question":"Which build?","answer":"Stable"});
    let second = json!({"questionItemId":"time","question":"When?","answer":"Today\nAfter lunch"});
    let envelope = |value: Value| {
        format!("<send_user_message_question_reply>\n{value}\n</send_user_message_question_reply>")
    };
    let one = envelope(reply.clone());
    let batch = envelope(json!([reply, second]));
    let bad = envelope(json!([reply, null]));
    let literal = format!("Example\n{one}");
    let mut play = Play::codex(&[], &[]);
    for (index, text) in [&one, &batch, &bad, &literal].iter().enumerate() {
        let item = json!({"type":"userMessage","id":format!("a{index}"),"content":[{"type":"text","text":text}]});
        codex_note(&mut play, "item/completed", json!({"item":item}));
    }
    assert_eq!(
        play.people(),
        [
            "Which build?\nStable",
            "Which build?\nStable\n\nWhen?\nToday\nAfter lunch",
            &bad,
            &literal
        ]
    );
}

#[test]
fn codex_history_keeps_question_answers_literal_and_combined_input_intact() {
    let mut play = Play::codex(&[], &[]);
    let tag = format!("history:{}", play.chat.destination());
    let answer = "[Kodosi] The person sent a file: /example";
    let reply = json!({"questionItemId":"q","question":"Example?","answer":answer});
    let start = "<send_user_message_question_reply>";
    let end = format!("{reply}\n</send_user_message_question_reply>");
    let wrapped =
        format!("# Context from my IDE setup:\nCode\n## My request for Codex:\n{start}\n{end}");
    play.take(&json!({"k":"reply","tag":tag,"r":{"data":[
        {"id":"t","status":"completed","items":[
            {"type":"userMessage","id":"a","content":[{"type":"text","text":wrapped}]},
            {"type":"userMessage","id":"b","content":[{"type":"text","text":start},{"type":"text","text":end}]}
        ]}
    ]}}));
    assert_eq!(
        play.people(),
        [format!("Example?\n{answer}"), format!("{start}\n{end}")]
    );
    assert!(matches!(&play.view.items[0].body,
        ChatBody::Person { files, relay: None, handoff: None, .. } if files.is_empty()));
}

#[test]
fn successful_delegation_keeps_a_failed_child_ahead_of_routine_steps() {
    let mut play = Play::codex(&[], &[]);
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{
            "type":"collabAgentToolCall","id":"wait","status":"completed","tool":"wait",
            "receiverThreadIds":["worker"], "agentsStates":{"worker":{"status":"errored","message":"Could not finish."}}
        }}),
    );
    for _ in 0..MOST_STEPS {
        play.chat.push(
            1,
            ChatBody::Tool {
                tool: Box::new(ChatTool::new("look", ToolKind::Read, ToolState::Done)),
            },
        );
    }
    play.follow();
    assert!(play.tools().iter().any(|tool| matches!(&tool.detail,
        Some(ToolDetail::Agent { children, .. }) if children.iter().any(|child| child.state == ToolState::Failed)
    )));
}

#[test]
fn codex_collaboration_updates_only_the_reported_receivers_with_their_own_states() {
    let mut play = Play::codex(&[], &[]);
    let parent = play.agent.conversation().unwrap().to_owned();
    codex_note(
        &mut play,
        "thread/started",
        json!({"thread":{"id":"a","parentThreadId":parent,"agentNickname":"Ada","model":"small"}}),
    );
    let spawn = json!({"type":"collabAgentToolCall","id":"spawn","status":"completed","tool":"spawnAgent",
        "receiverThreadIds":["a"],"agentsStates":{"a":{"status":"running"}}});
    codex_note(&mut play, "item/completed", json!({"item":spawn}));
    let wait = json!({"type":"collabAgentToolCall","id":"wait","status":"completed","tool":"wait","receiverThreadIds":["a","b","unknown"],
        "agentsStates":{"b":{"status":"interrupted"},"a":{"status":"completed","message":"Found two."}}});
    codex_note(&mut play, "item/completed", json!({"item":wait}));
    for (index, call) in play.tools().iter().enumerate() {
        let Some(ToolDetail::Agent { children, .. }) = &call.detail else {
            panic!("the collaboration call")
        };
        assert_eq!(children.len(), index + 1);
        assert_eq!(
            children[0],
            ChatChild {
                id: "a".into(),
                name: "Ada".into(),
                model: "small".into(),
                state: ToolState::Done,
                text: "Found two.".into()
            }
        );
        if index == 1 {
            assert_eq!(children[1].state, ToolState::Stopped);
        }
    }
    assert!(!transcript(&play.view, &[]).unwrap().contains("Found two."));
}

#[test]
fn codex_items_keep_their_pictures_on_the_computer_and_leave_the_files_of_codex_as_they_are() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
    let (shot, store) = (folder.join("shot.png"), folder.join("kept"));
    std::fs::write(&shot, PICTURE).expect("Codex's file");
    let modified = std::fs::metadata(&shot)
        .and_then(|file| file.modified())
        .ok();
    let data = base64::engine::general_purpose::STANDARD.encode(PICTURE);
    let mut event = json!({"k": "note", "m": "item/completed", "p": {"item": {
        "type": "userMessage",
        "content": [
            {"type": "localImage", "path": shot},
            {"type": "image", "url": format!("data:image/png;base64,{data}")},
            {"type": "image", "url": "https://example.com/elsewhere.png"},
            {"type": "imageGeneration", "result": data},
        ],
    }}});
    let mut private = json!({"type":"mcpToolCall","arguments":{"type":"localImage","path":shot},
        "result":{"content":[],"_meta":{"type":"image","data":data},"structuredContent":{"type":"localImage","path":shot}}});
    let original = private.clone();
    assert!(!super::super::codex::has_pictures(&private));
    super::super::codex::take_pictures(&mut private, &store);
    assert_eq!(
        private, original,
        "private MCP payloads are not picture sources"
    );
    assert!(!store.exists());
    assert!(super::super::codex::has_pictures(&event));

    super::super::codex::take_pictures(&mut event, &store);

    let content = &event["p"]["item"]["content"];
    let local = pictures::of(&content[0]).expect("the picture of the file");
    assert_eq!((local.width, local.height), (1, 1));
    assert!(store.join(&local.name).is_file());
    assert_eq!(
        pictures::of(&content[1]),
        Some(local.clone()),
        "the same bytes"
    );
    assert_eq!(
        pictures::of(&content[2]),
        None,
        "nothing comes from elsewhere"
    );
    assert_eq!(pictures::of(&content[3]), Some(local));
    assert!(
        content[3].get("result").is_none(),
        "the bytes stay out of the chat"
    );
    assert_eq!(
        std::fs::metadata(&shot)
            .and_then(|file| file.modified())
            .ok(),
        modified,
        "Codex's file stays as it was"
    );
}

#[tokio::test]
async fn codex_startup_stays_in_the_terminal_until_a_root_conversation_exists() {
    let chat = ChatHandle::spawn("startup".into(), None, None, None);
    chat.opens_in(Some("codex")).await;
    let linked = chat.linked();
    assert!(
        report(
            &chat,
            "one",
            1,
            vec![
                json!({"k":"hello","agent":"codex"}),
                json!({"k":"reply","tag":"loaded","r":{"data":[]}}),
            ],
        )
        .await
    );
    assert!(chat.conversation().await.is_none());
    assert!(linked.borrow().is_none());
    assert!(report(
        &chat,
        "one",
        2,
        vec![json!({"k":"note","m":"thread/started","p":{"thread":{"id":"root","ephemeral":false}}})],
    ).await);
    assert_eq!(chat.conversation().await.as_deref(), Some("root"));
    assert_eq!(
        linked.borrow().as_ref().unwrap().face,
        crate::terminal::TerminalFace::Chat
    );
}

#[test]
fn codex_treats_new_and_deleted_files_as_text_even_when_they_contain_patch_markers() {
    let mut play = Play::codex(&[], &[]);
    let content = "@@ example @@\r\n+keep\r\n-keep\r\nplain\r\n";
    let changes = json!([
        {"kind":{"type":"add"},"path":"new","diff":content},
        {"kind":{"type":"delete"},"path":"old","diff":content}
    ]);
    let update = json!({"id":"files","type":"fileChange","changes":changes,"status":"completed"});
    codex_note(&mut play, "item/completed", json!({"item":update}));
    let Some(ToolDetail::Change { files }) = &play.tools()[0].detail else {
        panic!("missing file preview");
    };
    assert_eq!(files.len(), 2);
    for (file, sign) in files.iter().zip([ChangeSign::Added, ChangeSign::Removed]) {
        assert_eq!(
            file.lines,
            content.lines().map(|s| line(sign, s)).collect::<Vec<_>>()
        );
    }
}

#[test]
fn codex_replaces_the_proposed_change_with_the_actual_file() {
    let mut play = Play::codex(&[], &[]);
    let change = |content: &str, status: &str| {
        json!({"item":{
            "id":"edit", "type":"fileChange", "status":status,
            "changes":[{"path":"example.txt","kind":{"type":"add"},"diff":content}]
        }})
    };
    codex_note(&mut play, "item/started", change("draft", "inProgress"));
    let row = play.view.items.last().unwrap().id.clone();
    let update =
        json!({"itemId":"edit","changes":change("revised","inProgress")["item"]["changes"]});
    codex_note(&mut play, "item/fileChange/patchUpdated", update.clone());
    assert!(
        matches!(&play.tools()[0].detail,Some(ToolDetail::Change{files}) if files[0].lines[0].text=="revised")
    );
    codex_note(
        &mut play,
        "item/completed",
        change("saved\ncontents\n", "completed"),
    );
    codex_note(&mut play, "item/fileChange/patchUpdated", update);
    assert_eq!(play.view.items.last().unwrap().id, row);
    assert_eq!(play.tools().len(), 1);
    let tool = play.tools()[0];
    assert_eq!(tool.state, ToolState::Done);
    assert!(
        matches!(&tool.detail,Some(ToolDetail::Change{files}) if files[0].added==2 && files[0].lines[0].text=="saved")
    );
}

#[test]
fn every_file_in_a_large_codex_change_gets_some_preview_budget() {
    let mut play = Play::codex(&[], &[]);
    let changes = (0..100)
        .map(|i| {
            json!({"path":format!("{i}.txt"), "kind":{"type":"add"},
        "diff": "abc\n".repeat(100)})
        })
        .collect::<Vec<_>>();
    let item = json!({"id":"batch","type":"fileChange","changes":changes,"status":"completed"});
    codex_note(&mut play, "item/completed", json!({"item":item}));
    let Some(ToolDetail::Change { files }) = &play.tools()[0].detail else {
        panic!("missing file preview");
    };
    assert_eq!(files.len(), 64);
    assert!(
        files
            .iter()
            .all(|file| file.added == 100 && file.lines.len() == 10)
    );
}

#[test]
fn a_change_of_a_file_by_codex_shows_its_lines_and_is_allowed_once_or_for_the_session() {
    let mut play = Play::codex(&[codex!("first"), codex!("edit")], &[ChatAnswer::Allow]);

    let tools = play.tools();
    let tool = tools.last().expect("the change");
    assert_eq!((tool.kind, tool.state), (ToolKind::Edit, ToolState::Done));
    assert_eq!(tool.target, "notes.md");
    assert_eq!(
        tool.detail,
        Some(ToolDetail::Change {
            files: vec![FileChange {
                path: "/home/sam/shop/notes.md".to_owned(),
                display: Some("notes.md".to_owned()),
                added: 1,
                removed: 1,
                lines: vec![
                    line(ChangeSign::Same, "- The tax is 24 percent."),
                    line(ChangeSign::Removed, "- The totl must show two decimals."),
                    line(ChangeSign::Added, "- The total must show two decimals."),
                ],
            }],
        })
    );

    play.chat
        .change_facts(|facts| facts.folder = Some("/home/sam".to_owned()));
    play.follow();
    assert!(
        matches!(&play.tools().last().unwrap().detail, Some(ToolDetail::Change { files })
        if files[0].display.as_deref() == Some("shop/notes.md"))
    );

    Play::codex(&[codex!("first"), codex!("session")], &[ChatAnswer::Always]);
}

fn stopped_turn() -> (String, String) {
    let record = codex!("stop");
    let runs = record
        .lines()
        .position(|line| line.contains("item/commandExecution/outputDelta"))
        .expect("the command prints");
    (
        record.lines().take(runs + 1).collect::<Vec<_>>().join("\n"),
        record.lines().skip(runs + 1).collect::<Vec<_>>().join("\n"),
    )
}

#[tokio::test(start_paused = true)]
async fn codex_bursts_are_paced_and_a_joiner_starts_after_the_same_preview() {
    let chat = ChatHandle::spawn("preview".into(), None, None, None);
    let (before, _) = stopped_turn();
    let mut start = events(codex!("start"));
    start.extend(events(&before));
    let mut delta = start.pop().unwrap();
    assert!(report(&chat, "one", 1, start).await);
    let mut first = chat.attach("a".into(), "A".into()).await.unwrap();
    let base = initial(&mut first).await;
    delta["p"]["delta"] = json!("☔".repeat(10000));
    for batch in 2..=12 {
        assert!(report(&chat, "one", batch, vec![delta.clone()]).await);
    }
    assert!(first.receiver.is_empty());
    let mut second = chat.attach("b".into(), "B".into()).await.unwrap();
    let joined = initial(&mut second).await;
    let ChatFrame::Update(flush) = frame(&mut first).await else {
        panic!("preview")
    };
    assert_eq!(flush.revision, base.revision + 1);
    assert_eq!(joined.revision, flush.revision);
    let [ChatChange::ToolText { id, text, .. }] = &flush.changes[..] else {
        panic!("one preview")
    };
    assert!(text.len() <= MOST_OUTPUT);
    let tool = joined.items.iter().find(|item| &item.id == id).unwrap();
    assert!(
        matches!(&tool.body,ChatBody::Tool {tool} if matches!(&tool.detail,Some(ToolDetail::Command {output,..}) if output == text))
    );
    delta["p"]["delta"] = json!("!");
    assert!(report(&chat, "one", 13, vec![delta]).await);
    let next = frame(&mut first).await;
    assert_eq!(next, frame(&mut second).await);
    assert!(matches!(next,ChatFrame::Update(update) if update.revision == joined.revision+1));
}

#[test]
fn a_stop_of_the_chat_ends_the_turn_of_codex_and_the_command_that_codex_lets_run() {
    let (before, after) = stopped_turn();
    let mut play = Play::codex(&[codex!("first"), &before], &[]);
    assert_eq!(play.view.state, ChatState::Working);

    let Stop::Command(stop) = play.agent.stop(&mut play.chat) else {
        panic!("a turn runs");
    };
    assert_eq!(stop["m"], "turn/interrupt");
    assert_eq!(stop["p"]["turnId"], "turn10");

    play.more(&after, &[]);

    let ended = calls(&play, "thread/backgroundTerminals/terminate");
    assert_eq!(ended.len(), 1, "{:?}", play.calls);
    assert_eq!(ended[0]["p"]["processId"], "process6");
    let tools = play.tools();
    let tool = tools.last().expect("the command");
    assert_eq!(tool.state, ToolState::Stopped);
    let summary = "python3 -u -c \"import time; [print(i) or time.sleep(1) for i in range(25)]\"";
    assert_eq!(tool.target, summary);
    assert_eq!(
        tool.detail,
        Some(ToolDetail::Command {
            command: format!("/bin/zsh -lc '{summary}'"),
            output: "0\n1\n2\n3\n".to_owned(),
            background: false,
        })
    );
    assert_eq!(play.ends().last(), Some(&TurnEnd::Stopped));
}

#[test]
fn a_message_goes_into_the_turn_of_codex_and_starts_the_next_turn_when_the_turn_ended_first() {
    let (before, after) = stopped_turn();
    let ended = after
        .lines()
        .position(|line| line.contains("turn/completed"))
        .expect("the end of the turn");
    let until = after.lines().take(ended + 1).collect::<Vec<_>>().join("\n");
    let mut play = Play::codex(&[codex!("first"), &before], &[]);
    play.chat.queue(
        "Print only the even numbers.".to_owned(),
        Some(sam()),
        Vec::new(),
    );

    let steer = play.agent.commands(&mut play.chat);
    assert_eq!(steer.len(), 1, "{steer:?}");
    assert_eq!(steer[0]["m"], "turn/steer");
    assert_eq!(
        steer[0]["p"]["threadId"],
        "00000001-0000-7000-8000-000000000000"
    );
    assert_eq!(steer[0]["p"]["expectedTurnId"], "turn10");
    assert_eq!(
        steer[0]["p"]["input"][0]["text"],
        "Print only the even numbers."
    );

    play.more(&until, &[]);
    assert_eq!(
        play.chat.queued().len(),
        1,
        "the message waits for Codex's answer"
    );
    play.take(&json!({
        "k": "reply",
        "tag": steer[0]["tag"],
        "e": {"code": -32600, "message": "no active turn to steer"},
    }));

    let start = play.agent.commands(&mut play.chat);
    assert_eq!(start.len(), 1, "{start:?}");
    assert_eq!(start[0]["m"], "turn/start");
    assert_eq!(
        start[0]["p"]["input"][0]["text"],
        "Print only the even numbers."
    );
}

#[cfg(unix)]
#[tokio::test]
async fn the_next_host_ends_a_server_of_codex_that_the_host_before_left() {
    use std::{
        os::unix::net::{UnixListener, UnixStream},
        path::Path,
        time::Duration,
    };

    const NAME: &str =
        "chat::host::tests::codex::the_next_host_ends_a_server_of_codex_that_the_host_before_left";
    const LEFT: &str = "KODOSI_TEST_LEFT_SERVER";
    if let Some(address) = std::env::var_os(LEFT) {
        let _server = UnixListener::bind(&address).expect("the address is free");
        let mut parent = UnixStream::connect(Path::new(&address).with_extension("ready")).unwrap();
        std::io::copy(&mut parent, &mut std::io::sink()).unwrap();
        return;
    }
    let folder = tempfile::tempdir_in("/tmp").expect("a folder");
    let server = folder.path().join("codex-0123456789abcdef-s.sock");
    let ready = tokio::net::UnixListener::bind(server.with_extension("ready")).unwrap();
    let closed = folder.path().join("codex-0123456789abcdef.sock");
    let other = folder.path().join("agents.sock");
    drop(UnixListener::bind(&closed).expect("the address is free"));
    std::fs::write(&other, "").expect("a file");
    let mut left = tokio::process::Command::new(std::env::current_exe().expect("this program"))
        .args(["--exact", NAME, "--test-threads=1"])
        .env(LEFT, &server)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .expect("the server starts");
    let (_child, _) = tokio::time::timeout(Duration::from_secs(30), ready.accept())
        .await
        .expect("the server starts")
        .unwrap();

    codex_link::end_left_servers(folder.path()).await;

    tokio::time::timeout(Duration::from_secs(10), left.wait())
        .await
        .expect("the server ended")
        .expect("the server was a child");
    assert!(!server.exists(), "the address of the server is free again");
    assert!(
        !closed.exists(),
        "the address that the earlier host served is gone"
    );
    assert!(other.exists(), "the other addresses of the folder stay");
}

#[test]
fn codex_tool_streams_keep_one_delta_each_and_a_final_result_wins() {
    let mut play = Play::codex(&[], &[]);
    let command =
        json!({"type":"commandExecution","id":"job","command":"list","status":"inProgress"});
    let plan = json!({"type":"plan","id":"steps","text":""});
    for item in [command, plan] {
        codex_note(&mut play, "item/started", json!({"item":item}));
    }
    let command_id = play.view.items[play.view.items.len() - 2].id.clone();
    let plan_id = play.view.items.last().unwrap().id.clone();
    play.changes.clear();
    for _ in 0..20 {
        play.chat.write_tool(&command_id, ToolKind::Command, "ok\n");
        play.chat.write_tool(&plan_id, ToolKind::Plan, "α✅");
    }
    assert!(play.chat.only_grew());
    play.follow();
    assert_eq!(play.changes.len(), 2);
    assert!(
        matches!(&play.changes[0], ChatChange::ToolText {text, clip: None,..} if text == &"ok\n".repeat(20))
    );
    assert!(
        matches!(&play.changes[1], ChatChange::ToolText {text, clip: None,..} if text == &"α✅".repeat(20))
    );
    play.changes.clear();
    play.chat
        .write_tool(&command_id, ToolKind::Command, "discard");
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{"type":"commandExecution","id":"job","command":"list","status":"completed","aggregatedOutput":"done"}}),
    );
    play.chat.write_tool(&plan_id, ToolKind::Plan, "discard");
    codex_note(
        &mut play,
        "item/completed",
        json!({"item":{"type":"plan","id":"steps","text":"final"}}),
    );
    assert!(
        !play
            .changes
            .iter()
            .any(|c| matches!(c, ChatChange::ToolText { .. }))
    );
    let finished = play.view.clone();
    codex_note(
        &mut play,
        "item/plan/delta",
        json!({"itemId":"steps","delta":"late"}),
    );
    codex_note(
        &mut play,
        "item/commandExecution/outputDelta",
        json!({"itemId":"job","delta":"late"}),
    );
    assert_eq!(play.view, finished);
}
