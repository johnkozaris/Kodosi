use super::*;

#[test]
fn copilot_does_not_resubmit_an_acknowledged_prompt_when_the_echo_was_lost() {
    let mut play = Play::new(Box::new(Copilot::default()));
    let hello = json!({"k":"hello","agent":"copilot","session":"same"});
    play.take(&hello);
    play.chat
        .queue("Count chairs".to_owned(), None, Vec::new())
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    assert_eq!(commands[0]["do"], "prompt");
    play.take(&json!({"k":"did","n":commands[0]["n"]}));
    play.agent.lost(&mut play.chat);
    play.agent.relinked(&mut play.chat);
    play.take(&hello);
    play.take(&json!({"k":"history","more":false,"events":[
        {"id":"logged","type":"user.message","data":{"content":"Count chairs"}}
    ]}));
    assert_eq!(play.people(), ["Count chairs"]);
    assert!(play.view.queued[0].refused.is_some());
    assert!(
        play.agent
            .commands(&mut play.chat)
            .iter()
            .all(|call| call["do"] != "prompt")
    );
    play.chat
        .queue("Count chairs".to_owned(), None, Vec::new())
        .unwrap();
    assert_eq!(play.agent.commands(&mut play.chat)[0]["do"], "prompt");
}

#[test]
fn copilot_returns_steered_prompt_unconfirmed_on_terminal_abort() {
    for (signal, idle) in [
        (
            json!({"k":"event","type":"abort","data":{}}),
            json!({"k":"event","type":"session.idle","data":{"aborted":true}}),
        ),
        (
            json!({"k":"event","type":"session.error","data":{"errorType":"network","message":"dropped"}}),
            json!({"k":"event","type":"session.idle","data":{}}),
        ),
    ] {
        let mut play = Play::new(Box::new(Copilot::default()));
        play.take(&json!({"k":"hello","agent":"copilot","session":"same"}));
        play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"t1"}}));
        play.chat
            .queue("Steered follow-up".to_owned(), None, Vec::new())
            .unwrap();
        let commands = play.agent.commands(&mut play.chat);
        assert_eq!(commands[0]["do"], "prompt");
        play.take(&json!({"k":"did","n":commands[0]["n"]}));
        play.take(&signal);
        play.take(&idle);
        assert_eq!(play.view.queued.len(), 1);
        assert!(play.view.queued[0].refused.is_some());
    }
}

#[test]
fn copilot_fills_only_the_missing_picture_of_the_original_step_or_drawing() {
    let mut play = Play::copilot("", &[]);
    for (call, name) in [("read", "view"), ("draw", "image_generation")] {
        play.take(&json!({"k":"event","type":"tool.execution_start","data":{
            "toolCallId":call,"toolName":name,"arguments":{"path":"scene.png","prompt":"A scene"}
        }}));
        play.take(
            &json!({"k":"event","type":"tool.execution_complete","data":{
                "toolCallId":call,"success":true,"pictures":[
                    {"picture":{"name":"picture-0123456789abcdef.png"}}, {}
                ]
            }}),
        );
    }
    let count = play.view.items.len();
    let arrived = json!({"k":"picture","picture":{"name":"picture-fedcba9876543210.png"},
        "slots":[{"call":"read","index":1},{"call":"read","index":0},{"call":"draw","index":1}]});
    play.take(&arrived);
    assert_eq!(play.view.items.len(), count);
    let seen = &play.tools()[0].pictures;
    assert_eq!(seen[0].name, "picture-0123456789abcdef.png");
    assert_eq!(seen[1].name, "picture-fedcba9876543210.png");
    assert!(play.tools()[1].pictures.is_empty());
    assert!(
        matches!(&play.view.items.last().unwrap().body, ChatBody::Pictures {pictures, text}
        if pictures == seen && text == "A scene")
    );

    play.take(&json!({"k":"rewind"}));
    play.take(&arrived);
    assert!(play.view.items.is_empty());
}

#[test]
fn completed_image_files_without_pixels_are_references_not_pictures_to_fetch() {
    let mut play = Play::copilot("", &[]);
    for (id, name, path, success) in [
        ("a", "view", "scene.PNG", true),
        ("b", "create", "next.webp", true),
        ("c", "view", "missing.jpg", false),
        ("d", "view", "source.rs", true),
        ("e", "image_generation", "", true),
    ] {
        play.take(&json!({"k":"event","type":"tool.execution_start","data":{
            "toolCallId":id,"toolName":name,"arguments":{"path":path,"prompt":"A scene"}
        }}));
        play.take(
            &json!({"k":"event","type":"tool.execution_complete","data":{
                "toolCallId":id,"success":success,"result":{"content":"saved_to: /sample/out.png"}
            }}),
        );
    }
    let tools = play.tools();
    assert!(tools.iter().all(|tool| tool.pictures.is_empty()));
    assert_eq!(tools[0].picture_target, "scene.PNG");
    assert_eq!(tools[1].picture_target, "next.webp");
    assert_eq!(tools[2].state, ToolState::Failed);
    assert!(tools[3].picture_target.is_empty());
    assert_eq!(tools[4].picture_target, "out.png");
    assert_eq!(tools[4].target, "out.png");
    assert_eq!(tools[4].kind, ToolKind::Write);
    assert!(
        !transcript(&play.view, &[])
            .unwrap()
            .contains("got a picture")
    );
}

#[test]
fn copilot_mcp_metadata_takes_precedence_over_a_matching_builtin_name() {
    let mut play = Play::copilot("", &[]);
    play.take(
        &json!({"k":"event","type":"tool.execution_start","at":100,"data":{
            "toolCallId":"c","toolName":"bash","mcpToolName":"find","mcpServerName":"docs",
            "arguments":{"query":"fonts","command":"private","headers":{"Authorization":"private"}}
        }}),
    );
    play.take(&json!({"k":"event","type":"tool.execution_progress","data":{
        "toolCallId":"c","progressMessage":"Reading pages","structuredContent":{"token":"private"}
    }}));
    assert!(
        matches!(&play.tools()[0].detail, Some(ToolDetail::Mcp{ output, .. }) if output == "Reading pages")
    );
    play.take(
        &json!({"k":"event","type":"tool.execution_complete","at":132,"data":{
            "toolCallId":"c","success":false,"error":{"message":"Page not found","data":"private"},
            "result":{"structuredContent":{"query":"private"},"_meta":{"token":"private"}}
        }}),
    );
    play.take(
        &json!({"k":"event","type":"tool.execution_progress","data":{
            "toolCallId":"c","progressMessage":"Late progress"
        }}),
    );
    let tool = play.tools()[0];
    assert_eq!(tool.state, ToolState::Failed);
    assert!(
        matches!(&tool.detail, Some(ToolDetail::Mcp { server, tool, input, output, error, ms:Some(32) })
        if server == "docs" && tool == "find" && input == "query: fonts" && output.is_empty() && error == "Page not found")
    );
    assert!(
        !serde_json::to_string(&play.view)
            .unwrap()
            .contains("private")
    );
}

#[test]
fn copilot_rewind_returns_pending_prompts_and_follows_the_retained_history() {
    let mut play = Play::copilot("", &[]);
    let person = |id| json!({"k":"event","id":id,"type":"user.message","data":{"content":"same"}});
    let answer =
        |id| json!({"k":"event","type":"assistant.message","data":{"messageId":id,"content":id}});
    play.chat
        .queue("same".to_owned(), Some(sam()), vec![])
        .unwrap();
    let first = play.agent.commands(&mut play.chat);
    play.take(&person("kept"));
    play.take(&answer("retained reply"));
    play.take(&json!({"k":"event","type":"session.idle"}));
    play.take(&person("removed"));
    play.take(&answer("withdrawn reply"));
    play.chat
        .queue("old draft".to_owned(), None, vec![])
        .unwrap();
    let handed = play.agent.commands(&mut play.chat);
    let before = play.view.destination.clone();

    play.take(&json!({"k":"rewind"}));
    assert_ne!(play.view.destination, before);
    assert!(play.answers().is_empty());
    assert_eq!(play.view.queued[0].said, "old draft");
    assert!(play.view.queued[0].refused.is_some());
    play.chat.queue("new".to_owned(), None, vec![]).unwrap();
    assert!(play.agent.commands(&mut play.chat).is_empty());
    play.take(&json!({"k":"history","more":true,"events":[person("kept")]}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    play.take(&json!({"k":"history","events":[answer("retained reply")]}));
    assert_eq!(play.answers(), ["retained reply"]);
    assert_eq!(play.view.state, ChatState::Idle);
    let sent = play.agent.commands(&mut play.chat);
    assert_eq!(sent[0]["text"], "new");
    assert_ne!(sent[0]["n"], first[0]["n"]);
    assert_ne!(sent[0]["n"], handed[0]["n"]);
    play.take(&json!({"k":"did","n":handed[0]["n"],"error":"late receipt"}));
    play.take(&json!({"k":"event","type":"user.message","data":{"content":"new"}}));
    play.take(&person("other"));
    assert_eq!(play.view.queued.len(), 1);
    assert_eq!(play.people(), ["same", "new", "same"]);
    let authors = play
        .view
        .items
        .iter()
        .filter_map(|item| match &item.body {
            ChatBody::Person { by, .. } => Some(by.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(authors, [Some(sam()), None, None]);
}

#[test]
fn copilot_rewinding_to_empty_clears_a_live_step_before_new_text_arrives() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"old"}}));
    play.take(&json!({"k":"event","type":"assistant.message_delta","data":{"messageId":"a","deltaContent":"old"}}));
    play.take(&json!({"k":"rewind"}));
    play.take(&json!({"k":"history","events":[]}));
    assert!(play.view.items.is_empty());
    assert_eq!(play.view.state, ChatState::Idle);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"new"}}));
    play.take(&json!({"k":"event","type":"assistant.message_delta","data":{"messageId":"a","deltaContent":"new"}}));
    play.take(&json!({"k":"event","type":"assistant.message","data":{"messageId":"a","content":"new reply"}}));
    assert_eq!(play.answers(), ["new reply"]);
    assert_eq!(play.view.state, ChatState::Working);
}

#[test]
fn copilot_follows_a_background_helper_until_the_worker_finishes() {
    let mut play = Play::copilot("", &[]);
    let event = |kind, data: Value| json!({"k":"event","type":kind,"agent":"helper","data":data});
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"parent"}}));
    play.take(&json!({"k":"event","type":"tool.execution_start","data":{
        "toolCallId":"launch","toolName":"task","arguments":{"description":"Check formatting","mode":"background"}
    }}));
    play.take(&event("subagent.started", json!({"toolCallId":"launch","agentName":"general-purpose","agentDisplayName":"Reviewer","executionMode":"background"})));
    play.take(&json!({"k":"event","type":"tool.execution_complete","data":{"toolCallId":"launch","success":true}}));
    assert_eq!(play.view.helpers.len(), 1);
    assert_eq!(play.view.helpers[0].name, "Reviewer");
    let read = |name| {
        event(
            "tool.execution_start",
            json!({"toolCallId":name,"toolName":"view","arguments":{"path":name}}),
        )
    };
    play.take(&read("one"));
    play.take(&read("two"));
    play.take(&read("two"));
    assert_eq!(play.view.helpers[0].steps, 2);
    assert_eq!(play.view.helpers[0].doing.as_ref().unwrap().target, "two");
    let done = |name| {
        event(
            "tool.execution_complete",
            json!({"toolCallId":name,"success":true}),
        )
    };
    play.take(&done("two"));
    assert_eq!(play.view.helpers[0].doing.as_ref().unwrap().target, "one");
    play.take(&done("one"));
    assert!(play.view.helpers[0].doing.is_none());
    play.take(&event(
        "assistant.message",
        json!({"messageId":"inside","content":"Checked."}),
    ));
    assert_eq!(play.view.helpers[0].said, "Checked.");
    assert!(play.answers().is_empty());
    play.take(&read("three"));
    play.take(
        &json!({"k":"ask","ask":"ask-helper","request":{"toolCallId":"three","kind":"read"}}),
    );
    play.take(&json!({"k":"event","type":"assistant.idle"}));
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.helpers.len(), 1);
    assert_eq!(play.view.asks.len(), 1);
    play.take(&event("subagent.failed", json!({"toolCallId":"launch"})));
    assert!(play.view.asks.is_empty());
    assert!(play.view.helpers.is_empty());
    assert_eq!(play.tools()[0].state, ToolState::Failed);
    play.take(&json!({"k":"event","type":"tool.execution_complete","data":{"toolCallId":"launch","success":true}}));
    assert_eq!(play.tools()[0].state, ToolState::Failed);
    play.take(&json!({"k":"event","type":"session.idle"}));
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn copilot_accepts_the_next_prompt_while_an_attached_shell_finishes() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"work"}}));
    play.take(&json!({"k":"event","type":"tool.execution_start","data":{
        "toolCallId":"cmd","toolName":"bash","arguments":{"command":"ls"}
    }}));
    play.take(&json!({"k":"event","type":"assistant.idle"}));
    assert_eq!(play.view.state, ChatState::Idle);
    assert_eq!(play.view.facts.background, 1);
    play.take(&json!({"k":"event","type":"tool.shell_output","data":{"toolCallId":"cmd","text":"file.txt"}}));
    play.take(&json!({"k":"event","type":"tool.execution_complete","data":{"toolCallId":"cmd","success":true}}));
    play.take(&json!({"k":"event","type":"session.idle"}));
    assert_eq!(play.view.facts.background, 0);
    assert_eq!(play.tools()[0].state, ToolState::Done);
    assert!(
        matches!(&play.tools()[0].detail, Some(ToolDetail::Command {output,..}) if output == "file.txt")
    );
    assert_eq!(play.ends(), [TurnEnd::Done]);
}

#[test]
fn copilot_groups_hosted_search_progress_per_response_position() {
    let mut play = Play::copilot("", &[]);
    let start = |id| json!({"k":"event","type":"assistant.turn_start","data":{"turnId":id}});
    let progress = |index, status| {
        json!({
            "k":"event","type":"assistant.server_tool_progress",
            "data":{"kind":"web_search","outputIndex":index,"status":status}
        })
    };
    play.take(&start("first"));
    play.take(&progress(3, "in_progress"));
    play.take(&progress(3, "searching"));
    play.take(&progress(4, "searching"));
    assert_eq!(play.tools().len(), 2);
    let active = play.view.now.clone();
    assert!(matches!(active, Some(ChatNow::Tool { .. })));
    play.take(&progress(3, "completed"));
    play.take(&progress(3, "searching"));
    assert_eq!(play.view.now, active);
    assert_eq!(play.tools()[0].state, ToolState::Done);
    assert_eq!(play.tools()[1].state, ToolState::Running);
    play.take(&start("second"));
    assert_eq!(play.tools()[1].state, ToolState::Stopped);
    play.take(&progress(3, "searching"));
    play.take(&progress(3, "completed"));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    play.take(&json!({"k":"event","type":"session.idle","data":{}}));
    play.take(&progress(3, "searching"));
    assert_eq!(play.tools().len(), 3);
    assert!(play.tools().iter().all(|tool| tool.kind == ToolKind::Web));
    assert_eq!(play.tools()[2].state, ToolState::Done);
}

#[test]
fn copilot_context_readings_belong_to_the_current_model_and_conversation() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.take(&json!({"k":"hello","session":"one","model":"a","effort":"high"}));
    let usage = json!({"k":"event","type":"session.usage_info","data":{"currentTokens":50,"tokenLimit":100}});
    play.take(&usage);
    play.take(&json!({"k":"event","type":"session.model_change","data":{"newModel":"a","contextTier":"long"}}));
    assert!(play.view.facts.context.is_none());
    assert_eq!(play.view.facts.effort.as_deref(), Some("high"));
    play.take(&usage);
    play.take(&json!({"k":"event","type":"session.context_changed","data":{"cwd":"/work"}}));
    assert_eq!(play.view.facts.folder.as_deref(), Some("/work"));
    assert_eq!(play.view.facts.context.as_ref().unwrap().used, 50);
    play.take(&json!({"k":"event","type":"session.context_cleared","data":{}}));
    assert!(play.view.facts.context.is_none());
    play.take(&usage);
    play.take(&json!({"k":"rewind"}));
    assert!(play.view.facts.context.is_none());
}

#[test]
fn copilot_keeps_a_streamed_reply_when_the_final_event_has_no_text() {
    for closing in [
        json!({"messageId":"a","content":""}),
        json!({"messageId":"a"}),
        json!({"messageId":"a","content":"\n "}),
    ] {
        let mut play = Play::copilot("", &[]);
        play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"t"}}));
        play.take(&json!({"k":"event","type":"assistant.message_delta",
            "data":{"messageId":"a","deltaContent":"I found the source."}}));
        let id = play.view.items[0].id.clone();
        play.take(&json!({"k":"event","type":"assistant.message","data":closing}));
        assert_eq!(play.answers(), ["I found the source."]);
        play.take(&json!({"k":"event","type":"assistant.message_delta",
            "data":{"messageId":"a","deltaContent":"Late."}}));
        play.take(&json!({"k":"event","type":"assistant.reasoning_delta",
            "data":{"reasoningId":"a","deltaContent":"Checking."}}));
        assert_eq!(play.answers(), ["I found the source."]);
        assert_eq!(play.view.items[0].id, id);
        assert!(matches!(
            play.view.items[0].body,
            ChatBody::Text { live: false, .. }
        ));
        play.take(&json!({"k":"event","type":"assistant.message",
            "data":{"messageId":"tool","content":""}}));
        play.take(&json!({"k":"event","type":"assistant.message_delta",
            "data":{"messageId":"tool","deltaContent":"Late."}}));
        play.take(&json!({"k":"event","type":"assistant.message",
            "data":{"messageId":"b","content":"Done."}}));
        play.take(&json!({"k":"event","type":"session.idle"}));
        assert_eq!(play.answers(), ["I found the source.", "Done."]);
    }
}

#[test]
fn copilot_finishing_one_reply_keeps_the_other_one_writing() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"run"}}));
    for id in ["one", "two"] {
        play.take(&json!({"k":"event","type":"assistant.message_delta",
            "data":{"messageId":id,"deltaContent":id}}));
    }
    let finish = |id, content| {
        json!({"k":"event","type":"assistant.message",
        "data":{"messageId":id,"content":content,
            "sources":[{"title":id,"url":format!("https://example.org/{id}")}]}})
    };
    play.take(&finish("two", "Second."));
    assert_eq!(play.answers(), ["one", "Second."]);
    assert_eq!(play.view.now, None);
    play.take(&finish("one", "First."));
    play.take(&finish("one", "First."));
    assert_eq!(play.answers(), ["First.", "Second."]);
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    let [_, first, _, second] = play.view.items.as_slice() else {
        panic!("each reply keeps its own sources")
    };
    for (row, label) in [(first, "one"), (second, "two")] {
        assert!(matches!(&row.body, ChatBody::Sources { sources } if sources[0].label == label));
    }
}

#[test]
fn copilot_steps_cannot_push_the_conversation_out_of_live_or_replayed_chat() {
    let mut events = vec![
        json!({"type":"user.message","data":{"content":"What changed?"}}),
        json!({"type":"assistant.message","data":{"messageId":"first","content":"The layout.",
            "sources":[{"title":"Design","url":"https://example.org/design"}]}}),
        json!({"type":"session.idle"}),
    ];
    for n in 2..200 {
        events.extend([
            json!({"type":"user.message","data":{"content":format!("Check panel {n}.")}}),
            json!({"type":"assistant.message","data":{"messageId":format!("panel-{n}"),"content":format!("Panel {n} fits.")}}),
            json!({"type":"session.idle"}),
        ]);
    }
    events.extend([
        json!({"type":"user.message","data":{"content":"Check the desktop too."}}),
        json!({"type":"assistant.message","data":{"messageId":"second","content":"Checking now."}}),
    ]);
    for n in 0..461 {
        let call = format!("view-{n}");
        events.push(json!({"type":"tool.execution_start","data":{
            "toolCallId":call,"toolName":"view","arguments":{"path":"view.png"}}}));
        let pictures = if n < 55 {
            vec![json!({"picture":{"name":format!("picture-{n:016x}.png")}})]
        } else {
            vec![]
        };
        events.push(json!({"type":"tool.execution_complete","data":{
            "toolCallId":call,"success":n >= 4,"pictures":pictures}}));
        if n % 100 == 0 {
            events.push(json!({"type":"assistant.reasoning","data":{
                "reasoningId":format!("r-{n}"),"content":"Checking the measurements."}}));
        }
    }
    let words = |kind: &str| {
        events
            .iter()
            .filter(|event| event["type"] == kind)
            .map(|event| event["data"]["content"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    for replay in [false, true] {
        let mut play = Play::copilot("", &[]);
        for group in events.chunks(40) {
            if replay {
                play.take(&json!({"k":"history","events":group,"more":true}));
            } else {
                for event in group {
                    let mut live = event.clone();
                    live["k"] = json!("event");
                    play.agent.apply(&mut play.chat, &live);
                }
                play.follow();
            }
        }
        assert_eq!(play.people(), words("user.message"));
        assert_eq!(play.answers(), words("assistant.message"));
        assert!(matches!(play.view.items[2].body, ChatBody::Sources { .. }));
        assert_eq!(
            play.tools()
                .iter()
                .map(|tool| tool.pictures.len())
                .sum::<usize>(),
            55
        );
        assert_eq!(play.tools().len(), 461);
        assert_eq!(
            play.tools()
                .iter()
                .filter(|tool| tool.state == ToolState::Failed)
                .count(),
            4
        );
        if replay {
            play.take(&json!({"k":"history","events":[]}));
            assert_eq!(play.people(), words("user.message"));
        }
        play.take(&json!({"k":"event","type":"assistant.message_delta","data":{"messageId":"next","deltaContent":"Done."}}));
        assert_eq!(play.answers().last(), Some(&"Done."));
    }
}

#[test]
fn a_copilot_user_event_at_the_history_boundary_is_shown_once_by_id() {
    let mut play = Play::new(Box::new(Copilot::default()));
    let record = json!({"id":"first","type":"user.message","data":{"content":"again"}});
    play.take(&json!({"k":"history","events":[record]}));
    for id in ["first", "second"] {
        play.take(&json!({"k":"event","id":id,"type":"user.message","data":{"content":"again"}}));
    }
    assert_eq!(play.people(), ["again", "again"]);
}

#[test]
fn copilot_retracts_only_the_refused_attempt_and_keeps_the_retry_in_one_turn() {
    let mut play = Play::copilot("", &[]);
    let mut send = |kind: &str, data: Value| {
        play.take(&json!({"k":"event","type":kind,"data":data}));
    };
    send("assistant.turn_start", json!({"turnId":"request"}));
    send(
        "assistant.message",
        json!({"messageId":"kept","content":"I checked."}),
    );
    send(
        "assistant.reasoning_delta",
        json!({"reasoningId":"s","deltaContent":"Summary"}),
    );
    send(
        "assistant.message",
        json!({"messageId":"answer","content":"Draft",
        "sources":[{"title":"Test","url":"https://example.org/test"}]}),
    );
    send(
        "assistant.message_delta",
        json!({"messageId":"partial","deltaContent":"Unfinished"}),
    );
    send(
        "assistant.message",
        json!({"messageId":"partial","content":""}),
    );
    let wait = |id| {
        json!({"k":"event","type":"assistant.service_tier_wait","data":{
            "turnId":id,"discardedMessageIds":["answer","partial","unseen"],"discardedReasoningIds":["s","missed"]
        }})
    };
    play.take(&wait("old"));
    assert_eq!(play.answers(), ["I checked.", "Draft", "Unfinished"]);
    play.take(&wait("request"));
    assert_eq!(play.view.now, Some(ChatNow::Retrying));
    for (kind, data) in [
        ("assistant.message_start", json!({"messageId":"partial"})),
        ("assistant.message_start", json!({"messageId":"unseen"})),
        (
            "assistant.message",
            json!({"messageId":"unseen","content":"Withdrawn before delivery"}),
        ),
        (
            "assistant.reasoning_delta",
            json!({"reasoningId":"missed","deltaContent":"Withdrawn before delivery"}),
        ),
        (
            "assistant.message_delta",
            json!({"messageId":"partial","deltaContent":"..."}),
        ),
        (
            "assistant.message",
            json!({"messageId":"answer","content":"Late"}),
        ),
        (
            "assistant.reasoning_delta",
            json!({"reasoningId":"s","deltaContent":"Late summary"}),
        ),
    ] {
        play.take(&json!({"k":"event","type":kind,"data":data}));
        assert_eq!(play.view.now, Some(ChatNow::Retrying));
    }
    assert_eq!(play.view.items.len(), 1);
    assert_eq!(play.answers(), ["I checked."]);
    play.take(&json!({"k":"event","type":"assistant.message_delta","data":{"messageId":"next","deltaContent":"Done"}}));
    play.take(&json!({"k":"event","type":"assistant.message","data":{"messageId":"next","content":"Done."}}));
    play.take(&json!({"k":"event","type":"session.idle","data":{}}));
    assert_eq!(play.answers(), ["I checked.", "Done."]);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(play.view.now, None);
}

#[test]
fn copilot_foreground_compaction_tracks_only_the_current_attempt() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"request"}}));
    let event = |kind, trigger, id| {
        json!({"k":"event","type":kind,"data":{
            "compactionAttemptId":id,"trigger":trigger
        }})
    };
    play.take(&event(
        "session.compaction_start",
        "threshold",
        "background",
    ));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    play.take(&event(
        "session.compaction_start",
        "context_limit_retry",
        "retry",
    ));
    assert_eq!(play.view.now, Some(ChatNow::Compacting));
    play.take(&event(
        "session.compaction_complete",
        "threshold",
        "background",
    ));
    assert_eq!(play.view.now, Some(ChatNow::Compacting));
    play.take(&event(
        "session.compaction_complete",
        "context_limit_retry",
        "retry",
    ));
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    play.take(&json!({"k":"event","type":"session.idle","data":{"aborted":true}}));
    assert_eq!(play.ends(), [TurnEnd::Stopped]);
}

#[test]
fn copilot_keeps_completed_reasoning_separate_from_the_reply_and_the_helpers() {
    let mut play = Play::copilot("", &[]);
    for (kind, data) in [
        ("assistant.message_start", json!({"messageId":"same"})),
        (
            "assistant.reasoning_delta",
            json!({"reasoningId":"same","deltaContent":"Count "}),
        ),
        (
            "assistant.reasoning_delta",
            json!({"reasoningId":"same","deltaContent":"first."}),
        ),
        (
            "assistant.reasoning",
            json!({"reasoningId":"same","content":"Count first."}),
        ),
        (
            "assistant.reasoning",
            json!({"reasoningId":"same","content":"Count first."}),
        ),
        (
            "assistant.message",
            json!({"messageId":"same","content":"Two.","reasoningOpaque":"private",
            "sources":[{"title":"Index","url":"https://example.org/index"}]}),
        ),
    ] {
        play.take(&json!({"k":"event","type":kind,"data":data}));
    }
    play.take(&json!({"k":"event","type":"assistant.reasoning","agent":"helper","data":{"reasoningId":"helper","content":"private"}}));
    let [thought, reply, source] = play.view.items.as_slice() else {
        panic!("the summary precedes its reply")
    };
    assert!(
        matches!(&thought.body, ChatBody::Reasoning { text,live:false } if text == "Count first.")
    );
    assert!(matches!(&reply.body, ChatBody::Text { text,.. } if text == "Two."));
    assert!(matches!(&source.body, ChatBody::Sources { sources } if sources.len() == 1));
    assert_eq!(
        transcript(&play.view, &[]).as_deref(),
        Some("Copilot CLI: Two.")
    );
    play.take(&json!({"k":"event","type":"assistant.reasoning_delta","data":{"reasoningId":"partial","deltaContent":"Visible before the stop."}}));
    play.take(&json!({"k":"event","type":"session.idle"}));
    assert!(
        matches!(&play.view.items.last().unwrap().body, ChatBody::Reasoning { text, live:false } if text == "Visible before the stop.")
    );
}

#[test]
fn copilot_does_not_infer_repeat_consent_from_the_command_name() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"tool.execution_start","data":{
        "toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}
    }}));
    play.take(&json!({"k":"ask","ask":"once","request":{
        "kind":"shell","toolCallId":"a","commands":[{"identifier":"ls"}]
    }}));
    let ask = &play.view.asks[0];
    assert_eq!(play.chat.provider_ask(&ask.id, &ChatAnswer::Always), None);
    assert_eq!(
        play.agent
            .decision(&mut play.chat, "once", &ChatAnswer::Allow, None),
        Some(json!({"kind":"approve-once"}))
    );
}

#[test]
fn always_allows_the_commands_of_copilot_for_the_session_and_the_next_one_asks_nothing() {
    let play = Play::copilot(copilot!("always"), &[ChatAnswer::Always]);

    let asked = play
        .changes
        .iter()
        .filter(|change| matches!(change, ChatChange::Asks { asks } if !asks.is_empty()))
        .count();
    assert_eq!(asked, 1, "only the first call asked");
    assert_eq!(
        play.tools()
            .iter()
            .map(|tool| tool.state)
            .collect::<Vec<_>>(),
        [ToolState::Done, ToolState::Done]
    );
}

#[test]
fn an_idle_report_during_copilot_withdrawal_does_not_lose_or_duplicate_the_message() {
    for withdrawn in [false, true] {
        let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
        let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
        play.chat
            .queue("Still needed".to_owned(), None, Vec::new())
            .unwrap();
        let prompt = play.agent.commands(&mut play.chat);
        assert_eq!(prompt[0]["steer"], true);
        play.stop();
        play.take(&json!({"k":"did","n":1}));
        play.take(&json!({"k":"event","type":"session.idle","data":{}}));
        assert_eq!(play.chat.queued().len(), 1);
        assert!(play.agent.commands(&mut play.chat).is_empty());
        if withdrawn {
            play.take(&json!({"k":"did","n":1,"back":true}));
        }
        play.take(&json!({"k":"did","stop":true}));
        let next = play.agent.commands(&mut play.chat);
        assert_eq!(next.len(), usize::from(withdrawn));
        if withdrawn {
            assert_eq!(next[0]["text"], "Still needed");
            assert!(next[0].get("steer").is_none());
        }
    }
}

#[test]
fn an_unconfirmed_copilot_withdrawal_stays_visible_without_blocking_or_resending() {
    for idle_first in [false, true] {
        let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
        let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
        play.chat
            .queue("Uncertain".to_owned(), None, Vec::new())
            .unwrap();
        play.chat
            .queue("Next".to_owned(), None, Vec::new())
            .unwrap();
        assert_eq!(play.agent.commands(&mut play.chat).len(), 1);
        play.stop();
        let idle = json!({"k":"event","type":"session.idle","data":{}});
        let failed = json!({"k":"did","stop":true,"timedOut":true});
        for event in if idle_first {
            [&idle, &failed]
        } else {
            [&failed, &idle]
        } {
            play.take(event);
        }
        assert!(play.view.queued[0].refused.is_some());
        assert!(play.view.queued[0].given.is_none());
        let commands = play.agent.commands(&mut play.chat);
        assert_eq!(commands.len(), 1);
        assert_eq!(commands[0]["text"], "Next");
    }
}

#[test]
fn a_failed_copilot_stop_surfaces_the_error_and_can_be_retried() {
    let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
    let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
    play.stop();
    assert!(matches!(play.agent.stop(&mut play.chat), Stop::Nothing));
    play.take(&json!({"k":"did","stop":true,"error":"Stop refused"}));
    assert!(matches!(
        &play.view.items.last().unwrap().body,
        ChatBody::Note { note: ChatNote::Failed { error, .. } } if error == "Stop refused"
    ));
    assert!(matches!(play.agent.stop(&mut play.chat), Stop::Command(_)));
}

#[test]
fn a_stop_takes_back_the_message_that_copilot_has_not_read_and_sends_it_after_the_turn() {
    let (running, _) = split_at(copilot!("always"), "\"session.idle\"");
    let mut play = Play::copilot(&running, &[ChatAnswer::Always]);
    play.chat
        .queue("Also count the pens.".to_owned(), Some(sam()), Vec::new());
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 1, "text": "Also count the pens.", "steer": true})]
    );
    play.take(&json!({"k": "did", "n": 1}));
    assert_eq!(
        play.view.queued[0].given,
        Some(ChatGiven::Step),
        "Copilot has the message"
    );

    play.stop();
    assert_eq!(play.calls.last(), Some(&json!({"do": "stop", "back": [1]})));
    play.take(&json!({"k": "did", "n": 1, "back": true}));
    assert_eq!(
        play.view.queued[0].given, None,
        "Copilot gave the message back"
    );
    assert!(
        play.agent.commands(&mut play.chat).is_empty(),
        "the message waits for the end of the stopped turn"
    );

    play.take(&json!({"k":"did","stop":true}));
    for kind in ["abort", "session.idle"] {
        play.take(&json!({"k": "event", "type": kind, "data": {}, "at": 1_795_270_669_615_u64}));
    }
    assert_eq!(play.ends().last(), Some(&TurnEnd::Stopped));
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "Also count the pens."})]
    );
}

#[test]
fn copilot_dispatches_commands_without_waiting_for_a_prompt_echo() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.take(&json!({"k":"hello","agent":"copilot"}));
    play.take(&json!({"k":"commands","commands":[
        {"name":"compact","description":"Summarize","hint":"[focus]"},
        {"name":"review","description":"Review changes"}
    ]}));
    for (n, line) in [(1, "/compact keep the checklist"), (2, "/review")] {
        play.chat.queue(line.to_owned(), None, Vec::new()).unwrap();
        assert_eq!(
            play.agent.commands(&mut play.chat),
            [json!({"do":"command","n":n,"text":line})]
        );
        play.take(&json!({"k":"did","n":n}));
        assert!(play.view.queued.is_empty());
    }
    assert!(
        play.view
            .commands
            .iter()
            .any(|entry| entry.name == "review")
    );
    play.chat.queue_prompt("/compact", None).unwrap();
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do":"prompt","n":3,"text":"/compact"})]
    );
}

#[test]
fn copilot_retires_the_unconfirmed_id_even_after_a_terminal_only_command() {
    let mut play = Play::new(Box::new(Copilot::default()));
    let hello = json!({"k":"hello","agent":"copilot","session":"same"});
    play.take(&hello);
    play.chat
        .queue("/picker".to_owned(), None, Vec::new())
        .unwrap();
    let sent = play.agent.commands(&mut play.chat);
    play.take(&json!({"k":"did","n":sent[0]["n"],"terminal":true}));
    let uncertain = play
        .chat
        .queue("/review".to_owned(), None, Vec::new())
        .unwrap();
    let started = play.agent.commands(&mut play.chat);
    assert_eq!(started[0]["text"], "/review");
    play.chat
        .queue("Next".to_owned(), None, Vec::new())
        .unwrap();
    play.agent.lost(&mut play.chat);
    play.take(&hello);
    assert!(
        play.view
            .queued
            .iter()
            .any(|q| q.terminal && q.text == "/picker")
    );
    assert!(
        play.view
            .queued
            .iter()
            .any(|q| q.id == uncertain && q.refused.is_some())
    );
    let sent = play.agent.commands(&mut play.chat);
    assert_eq!(sent[0]["text"], "Next");
}

#[test]
fn copilot_stop_and_error_release_manual_compaction_without_losing_the_next_message() {
    for failed in [false, true] {
        let mut play = Play::copilot("", &[]);
        play.take(&json!({"k":"event","type":"session.compaction_start","data":{"trigger":"manual","compactionAttemptId":"one"}}));
        play.chat
            .queue("Later".to_owned(), None, Vec::new())
            .unwrap();
        assert!(play.agent.commands(&mut play.chat).is_empty());
        if failed {
            play.take(&json!({"k":"event","type":"session.error","data":{"message":"Failed"}}));
        } else {
            play.stop();
            assert_eq!(play.calls.last().unwrap()["do"], "stop");
            play.take(&json!({"k":"did","stop":true}));
        }
        assert_eq!(play.view.state, ChatState::Idle);
        assert_eq!(play.agent.commands(&mut play.chat)[0]["text"], "Later");
    }
}

#[test]
fn copilot_s_link_changes_only_allowed_commands() {
    let mut play = Play::new(Box::new(Copilot::default()));
    assert_eq!(
        play.agent.change("/model gpt-6 --effort=high"),
        None,
        "a Copilot without its link takes no change from the chat"
    );
    play.take(&json!({"k": "hello", "agent": "copilot"}));
    for typed in ["/model gpt-6", "/permissions allow-all"] {
        assert_eq!(
            play.agent.change(typed),
            None,
            "a command of Copilot's terminal stays one, with its own questions there"
        );
    }
    let window = play.agent.change("/model --context=long_context").unwrap();
    assert_eq!(
        (&window["do"], &window["text"]),
        (&json!("change"), &json!("/model --context=long_context"))
    );
    assert!(play.agent.change("/rename Login fix").is_some());
}

#[tokio::test]
async fn replaying_the_same_copilot_conversation_keeps_its_message_receipts() {
    let chat = ChatHandle::spawn("retry".into(), None, None, None);
    let hello = || vec![json!({"k":"hello", "agent":"copilot", "session":"one"})];
    assert!(report(&chat, "first", 1, hello()).await);
    let mut viewer = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let first = initial(&mut viewer).await.destination;
    accepted(&mut viewer, &message(&first, "accepted", "Earlier")).await;

    assert!(report(&chat, "second", 1, hello()).await);
    let again = snapshot(&chat).await;
    assert_ne!(again.destination, first);
    accepted(
        &mut viewer,
        &message(&again.destination, "accepted", "Earlier"),
    )
    .await;
    assert_eq!(snapshot(&chat).await.queued, again.queued);
}

#[test]
fn copilot_reports_the_shell_exit_even_when_the_tool_delivered_its_result() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{}}));
    for (call, code) in [("missing", 1), ("retry", 0)] {
        play.take(&json!({"k":"event","type":"tool.execution_start","data":{
            "toolCallId":call,"toolName":"bash","arguments":{"command":"ls reading"}
        }}));
        play.take(
            &json!({"k":"event","type":"tool.execution_complete","data":{
                "toolCallId":call,"success":true,"shellExecution":{"exitCode":code},
                "result":{"content":"command output"}
            }}),
        );
    }
    play.take(&json!({"k":"event","type":"session.idle"}));
    assert_eq!(play.tools()[0].state, ToolState::Failed);
    assert_eq!(play.tools()[1].state, ToolState::Done);
    assert_eq!(play.ends(), [TurnEnd::Done]);
    assert_eq!(
        transcript(&play.view, &[]).as_deref(),
        Some("  ran ls reading (failed)\n  ran ls reading")
    );
}

#[test]
fn copilot_shell_output_is_incremental_and_stops_after_the_final_result() {
    let mut play = Play::copilot("", &[]);
    play.take(&json!({"k":"event","type":"assistant.turn_start","data":{"turnId":"work"}}));
    play.take(&json!({"k":"event","type":"tool.execution_start","data":{
        "toolCallId":"a","toolName":"bash","arguments":{"command":"list"}
    }}));
    play.changes.clear();
    let piece =
        json!({"k":"event","type":"tool.shell_output","data":{"toolCallId":"a","text":"ok🙂\n"}});
    for _ in 0..20 {
        play.agent.apply(&mut play.chat, &piece);
    }
    assert!(play.chat.only_grew());
    play.follow();
    assert!(
        matches!(play.changes.as_slice(), [ChatChange::ToolText {text, clip: None,..}] if text == &"ok🙂\n".repeat(20))
    );
    play.take(
        &json!({"k":"event","type":"tool.execution_complete","data":{
            "toolCallId":"a","success":true,"result":{"content":"finished"}
        }}),
    );
    let before = play.view.revision;
    play.take(&piece);
    assert_eq!(play.view.revision, before);
    assert!(
        matches!(&play.tools()[0].detail, Some(ToolDetail::Command {output,..}) if output == &"ok🙂\n".repeat(20))
    );
}

#[test]
fn copilot_multi_file_apply_patch_preserves_every_changed_file() {
    for count in [2_u32, 3, 8, 16, 64] {
        let paths: Vec<_> = (0..count).map(|i| format!("/work/α {i}.py")).collect();
        let mut patch = String::from("*** Begin Patch\n");
        let mut diff = String::new();
        for (index, path) in paths.iter().enumerate() {
            patch.push_str(&format!("*** Update File: {path}\n"));
            diff.push_str(&format!(
                "\ndiff --git a{path} b{path}\n--- a{path}\n+++ b{path}\n"
            ));
            if index % 2 == 0 {
                diff.push_str("@@ -1,1 +1,1 @@\n-x = 1\n+x = 2\n");
            } else {
                diff.push_str("@@ -1,1 +1,2 @@\n y = 1\n+y = 2\n");
            }
        }
        patch.push_str("*** End Patch");
        let mut play = Play::copilot("", &[]);
        play.take(&json!({
            "k": "event", "type": "tool.execution_start", "at": 1000,
            "data": { "toolCallId": "p1", "toolName": "apply_patch", "arguments": patch }
        }));
        play.take(&json!({
            "k": "event", "type": "tool.execution_complete", "at": 1100,
            "data": {
                "toolCallId": "p1", "success": true,
                "result": { "content": format!("Modified {count} file(s)"), "detailedContent": diff }
            }
        }));
        let tools = play.tools();
        let tool = tools.last().expect("patch tool");
        let Some(ToolDetail::Change { files }) = &tool.detail else {
            panic!("expected a patch, got {:?}", tool.detail);
        };
        assert_eq!(files.len(), paths.len());
        for (index, file) in files.iter().enumerate() {
            assert_eq!(file.path, paths[index]);
            assert_eq!((file.added, file.removed), (1, u32::from(index % 2 == 0)));
        }
    }
}

#[test]
fn copilot_marks_initial_prompt_starting_and_keeps_its_id_when_echoed() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.more(copilot!("start"), &[]);
    let queued = play
        .chat
        .queue("hello".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();

    assert_eq!(commands.len(), 1);
    assert_eq!(play.view.queued.len(), 1);
    assert!(
        play.view.queued[0].starting,
        "idle prompt must render in thread without flashing queued"
    );
    assert_eq!(play.view.now, Some(ChatNow::Waiting));
    assert!(!play.chat.can_stop(play.view.revision));

    play.take(&json!({"k": "event", "t": 1, "type": "user.message", "data": {"content": "hello"}}));
    play.follow();
    assert!(play.view.queued.is_empty());
    assert_eq!(play.view.now, Some(ChatNow::Thinking));
    assert_eq!(
        play.view.items.last().map(|item| item.id.as_str()),
        Some(queued.as_str())
    );
}
