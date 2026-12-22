use super::*;

#[test]
fn always_gives_the_agent_its_own_offer_and_the_next_call_asks_nothing() {
    let play = Play::of(record!("always"), &[ChatAnswer::Always]);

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
    assert_eq!(play.answers(), ["27.28", "27.28"]);
}

#[test]
fn a_claude_offer_never_grants_unlisted_rules_or_directories() {
    for suggestion in [
        json!({"type":"addRules","behavior":"allow","destination":"session","rules":[
            {"toolName":"Read","ruleContent":"./notes"},
            {"toolName":"Edit","ruleContent":"./other"}
        ]}),
        json!({"type":"addDirectories","destination":"session","directories":["/tmp/notes","/tmp/other"]}),
        json!({"type":"removeRules","destination":"session","rules":[]}),
    ] {
        let mut play = Play::default();
        play.take(&json!({"k":"ask","ask":"multi","tool":"Read","input":{"file_path":"./notes"},"suggestions":[suggestion]}));
        let decision = play
            .agent
            .decision(&mut play.chat, "multi", &ChatAnswer::Always, None);
        assert!(decision.is_none(), "{decision:?}");
        assert!(matches!(
            &play.view.asks[0].body,
            AskBody::Permission { always: None, .. }
        ));
        assert_eq!(
            play.agent
                .decision(&mut play.chat, "multi", &ChatAnswer::Allow, None),
            Some(json!({"behavior":"allow"}))
        );
    }
}

#[test]
fn a_plan_waits_for_approval_and_a_refusal_without_words_stops_the_turn() {
    let approval = ChatAnswer::Plan {
        choice: PlanChoice::Ask,
    };
    let play = Play::of(
        record!("plan"),
        &[approval, ChatAnswer::Deny { text: None }],
    );

    let planned = play.changes.iter().any(|change| {
        matches!(change, ChatChange::Asks { asks } if asks.iter().any(|ask| {
            matches!(&ask.body, AskBody::Plan { text, choices } if text.starts_with("# Add a discount field")
                && choices == &[PlanChoice::Auto, PlanChoice::Ask])
        }))
    });
    assert!(planned, "the plan showed for approval");
    let [proposal, write] = play.tools()[..] else {
        panic!(
            "the search for a tool, the file of the plan and the call that the agent did not finish are no items"
        );
    };
    assert_eq!(
        (proposal.kind, proposal.state),
        (ToolKind::Plan, ToolState::Done)
    );
    assert_eq!(
        (write.kind, write.state),
        (ToolKind::Write, ToolState::Denied)
    );
    assert_eq!(write.target, "items.json");
    assert_eq!(play.view.facts.mode, Some(ChatMode::Ask));
    assert_eq!(play.view.asks, [] as [ChatAsk; 0]);
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn a_message_that_a_stop_in_the_terminal_dropped_waits_for_the_next_turn_of_claude_code() {
    let mut play = Play::of(record!("text"), &[]);
    play.chat.queue(
        "Use the staging database.".to_owned(),
        Some(sam()),
        Vec::new(),
    );
    let sent = json!({"do": "prompt", "n": 1, "text": "Use the staging database."});
    assert_eq!(play.agent.commands(&mut play.chat), [sent]);

    let stopped = "the prompt was removed from the queue before it ran";
    play.take(&json!({"k": "did", "n": 1, "drop": stopped}));
    assert_eq!(play.view.queued[0].refused, None, "a stop refuses nothing");
    assert!(
        play.agent.commands(&mut play.chat).is_empty(),
        "Claude Code takes nothing until a person writes to it"
    );

    play.take(&json!({"k": "turn"}));
    play.take(&json!({"k": "turnEnd", "reason": "answer"}));
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "Use the staging database."})]
    );
    let blocked = "a hook answered without passing the prompt on";
    play.take(&json!({"k": "did", "n": 2, "drop": blocked}));
    assert_eq!(play.view.queued[0].refused.as_deref(), Some(blocked));
}

#[test]
fn a_message_that_claude_code_held_waits_in_the_chat_again_when_it_ends() {
    let mut play = Play::of(record!("text"), &[]);
    play.take(&json!({"k": "turn"}));
    play.chat
        .queue("Also count the pens.".to_owned(), Some(sam()), Vec::new());
    assert_eq!(play.agent.commands(&mut play.chat).len(), 1);

    play.take(&json!({"k": "end", "reason": "prompt_input_exit"}));
    assert_eq!(
        play.view.queued[0].given, None,
        "the person can take it back"
    );
    play.take(&events(record!("text"))[0]);
    assert_eq!(
        play.agent.commands(&mut play.chat),
        [json!({"do": "prompt", "n": 2, "text": "Also count the pens."})]
    );
}

#[test]
fn claude_does_not_replay_a_command_on_exit_or_after_a_hook_drops_it() {
    for end in [
        json!({"k":"end","reason":"prompt_input_exit"}),
        json!({"k":"did","n":1,"drop":"Blocked by a hook"}),
    ] {
        let hello = json!({"k":"hello","agent":"claude","session":"same"});
        let mut play = Play::default();
        play.take(&hello);
        play.chat.queue("/compact".to_owned(), None, Vec::new());
        assert_eq!(play.agent.commands(&mut play.chat)[0]["n"], 1);
        play.take(&end);
        play.take(&hello);
        assert!(play.view.queued[0].refused.is_some());
        play.chat.queue("Next".to_owned(), None, Vec::new());
        play.agent.retry();
        assert_eq!(play.agent.commands(&mut play.chat)[0]["text"], "Next");
    }
}

#[test]
fn streamed_claude_blocks_finish_in_place_without_entering_the_handoff() {
    let mut play = Play::default();
    for event in [
        json!({"k":"step"}),
        json!({"k":"think","block":0,"text":"Checking "}),
        json!({"k":"think","block":0,"text":"the totals."}),
        json!({"k":"text","block":1,"text":"There are two."}),
        json!({"k":"stepEnd"}),
        json!({"k":"row","door":"response","uuid":"one","content":[
            {"type":"thinking","text":"Checking the totals."},
            {"type":"redacted_thinking","data":"private"},
            {"type":"text","text":"There are two."}
        ]}),
        json!({"k":"row","door":"response","agent":"helper","uuid":"two","content":[
            {"type":"thinking","text":"private helper"}
        ]}),
    ] {
        play.take(&event);
    }
    let [thought, reply] = play.view.items.as_slice() else {
        panic!("no duplicate final blocks")
    };
    assert!(
        matches!(&thought.body, ChatBody::Reasoning { text, live: false } if text == "Checking the totals.")
    );
    assert!(play.changes.iter().any(|change| matches!(change, ChatChange::Text { id, text } if *id == thought.id && text == "the totals.")));
    assert!(matches!(&reply.body, ChatBody::Text { live: false, .. }));
    assert_eq!(
        transcript(&play.view, &[]).as_deref(),
        Some("Agent: There are two.")
    );
}

#[tokio::test(start_paused = true)]
async fn claude_waits_for_its_own_stored_row_even_during_a_long_tool() {
    let mut play = Play::of(record!("text"), &[]);
    play.take(&json!({"k":"turn"}));
    let id = play
        .chat
        .queue("Follow up".to_owned(), Some(sam()), Vec::new())
        .unwrap();
    let request = play.agent.commands(&mut play.chat).remove(0);
    tokio::time::advance(std::time::Duration::from_mins(3)).await;
    play.agent.back(&mut play.chat);
    play.take(&json!({"k":"did","n":request["n"]}));
    tokio::time::advance(std::time::Duration::from_mins(3)).await;
    play.agent.back(&mut play.chat);
    let row = |door: &str, plugin: &str, uuid: &str| {
        json!({
            "k":"row","door":door,"origin":{"kind":"plugin","name":plugin,"asUser":true},
            "uuid":uuid,"content":[{"type":"text","text":"Follow up"}]
        })
    };
    play.take(&row("queue", "kodosi", "queued"));
    play.take(&row("prompt", "other", "other"));
    assert_eq!(play.view.queued[0].id, id);
    assert_eq!(play.view.queued[0].given, Some(ChatGiven::Step));
    assert!(play.view.queued[0].refused.is_none() && play.agent.has(&id));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    let delivered = row("delivery", "kodosi", "read");
    play.take(&delivered);
    play.take(&delivered);
    assert!(play.view.queued.is_empty());
    let last = play.view.items.last().unwrap();
    assert_eq!(last.id, id);
    assert!(matches!(&last.body, ChatBody::Person { by, .. } if *by == Some(sam())));
    assert_eq!(
        play.people().iter().filter(|s| **s == "Follow up").count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn claude_returns_a_missing_prompt_receipt_without_resubmitting_it() {
    let mut play = Play::default();
    play.take(&json!({"k":"hello","agent":"claude","session":"same"}));
    let id = play
        .chat
        .queue("Run once".to_owned(), None, vec![])
        .unwrap();
    let sent = play.agent.commands(&mut play.chat);
    tokio::time::advance(std::time::Duration::from_mins(2)).await;
    play.agent.back(&mut play.chat);
    assert!(play.agent.has(&id));
    play.take(&json!({"k":"did","n":sent[0]["n"]}));
    tokio::time::advance(std::time::Duration::from_mins(2)).await;
    play.agent.back(&mut play.chat);
    play.follow();
    let row = &play.view.queued[0];
    assert!(row.refused.is_some() && !row.starting && row.given.is_none());
    assert!(!play.agent.has(&id));
    play.chat.queue("Next".to_owned(), None, vec![]);
    play.agent.retry();
    let next = play.agent.commands(&mut play.chat);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0]["text"], "Next");
    play.take(&json!({
        "k":"row","door":"prompt","origin":{"kind":"plugin","name":"kodosi","asUser":true},
        "uuid":"late","content":[{"type":"text","text":"Run once"}]
    }));
    assert_eq!(play.view.items.last().unwrap().id, id);
    assert_eq!(play.view.queued.len(), 1);
    assert_eq!(play.view.queued[0].text, "Next");
}

#[test]
fn claude_never_replays_an_accepted_or_refused_prompt_on_exit() {
    for outcome in [
        json!({"k":"did","n":1}),
        json!({"k":"did","n":1,"drop":"A hook refused it"}),
        json!({"k":"did","n":1,"error":"Cannot submit"}),
    ] {
        let hello = json!({"k":"hello","agent":"claude","session":"same"});
        let mut play = Play::default();
        play.take(&hello);
        play.chat.queue("Once".to_owned(), None, vec![]);
        assert_eq!(play.agent.commands(&mut play.chat).len(), 1);
        play.take(&outcome);
        play.take(&json!({"k":"end","reason":"prompt_input_exit"}));
        play.take(&hello);
        let refused = play.view.queued[0].refused.as_deref().unwrap();
        if let Some(reason) = outcome["drop"].as_str().or(outcome["error"].as_str()) {
            assert_eq!(refused, reason);
        } else {
            assert!(refused.contains("unconfirmed"));
        }
        assert!(play.agent.commands(&mut play.chat).is_empty());
    }
}

#[test]
fn claude_does_not_resubmit_handed_prompt_after_relink() {
    let mut play = Play::new(Box::new(Claude::default()));
    let hello = json!({"k":"hello","agent":"claude","session":"same"});
    play.take(&hello);
    play.chat
        .queue("Do once".to_owned(), None, Vec::new())
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    assert_eq!(commands[0]["do"], "prompt");
    play.agent.lost(&mut play.chat);
    play.agent.relinked(&mut play.chat);
    play.take(&hello);
    assert_eq!(play.view.queued.len(), 1);
    assert!(play.view.queued[0].refused.is_some());
    assert!(
        play.agent
            .commands(&mut play.chat)
            .iter()
            .all(|call| call["do"] != "prompt")
    );
}

#[test]
fn reconnecting_only_keeps_messages_for_the_same_conversation() {
    for name in ["claude", "copilot", "codex", "antigravity"] {
        for resume in ["first", "second"] {
            let mut play = Play::new(agent::named(name).unwrap());
            let hello = |session: &str| {
                json!({
                    "k":"hello","agent":name,"session":session,"start":{"resume":session},
                    "started":{"agentCapabilities":{"loadSession":true}}
                })
            };
            play.take(&hello("first"));
            if name == "codex" {
                open_thread(&mut play, "first");
            } else if name == "antigravity" {
                play.take(&json!({"k":"reply","tag":"session:load","r":{}}));
            }
            let key = play.chat.facts().draft_key.clone().unwrap();
            let id = play
                .chat
                .queue(
                    "Only for the first conversation".to_owned(),
                    None,
                    Vec::new(),
                )
                .unwrap();
            play.agent.lost(&mut play.chat);
            play.agent.relinked(&mut play.chat);
            play.take(&hello(resume));
            if resume == "first" {
                assert_eq!(
                    play.chat.facts().draft_key.as_ref(),
                    Some(&key),
                    "{name}: a device drops attached files when the key changes"
                );
            }
            if name == "codex" {
                open_thread(&mut play, resume);
            } else if name == "antigravity" {
                play.take(&json!({"k":"reply","tag":"session:load","r":{}}));
            }
            assert_eq!(
                play.chat.facts().draft_key.as_ref().unwrap() == &key,
                resume == "first",
                "{name} {resume}"
            );
            assert_eq!(play.view.queued[0].id, id);
            assert_eq!(
                play.view.queued[0].refused.is_none(),
                resume == "first",
                "{name} {resume}"
            );
            assert_eq!(
                play.chat.queued().len(),
                usize::from(resume == "first"),
                "{name} {resume}"
            );
        }
    }
}

#[test]
fn claude_restores_markup_prompts_without_exposing_provider_messages() {
    let mut play = Play::new(Box::new(Claude::default()));
    play.take(&json!({"k":"hello","agent":"claude","session":"same"}));
    play.take(&json!({"k":"history","rows":[
        {"role":"user","text":"<main>Example</main> Please explain this."},
        {"role":"assistant","text":"A main element."},
        {"role":"user","text":"<bash-input>pwd</bash-input>"},
        {"role":"user","text":"<bash-stdout>local output</bash-stdout><bash-stderr></bash-stderr>"},
        {"role":"user","text":"  <local-command-stdout>local output</local-command-stdout>"},
        {"role":"user","text":"<task-notification>done</task-notification>"},
        {"role":"user","text":"<teammate-message teammate_id='x'>done</teammate-message>"},
        {"role":"user","text":"[Request interrupted by user]"},
        {"role":"user","text":"<config port='80'/> Is this correct?"}
    ]}));
    assert_eq!(
        play.people(),
        [
            "<main>Example</main> Please explain this.",
            "<config port='80'/> Is this correct?"
        ]
    );
    assert_eq!(play.answers(), ["A main element."]);
}

#[test]
fn claude_restores_tool_outcomes_and_finishes_a_pending_read_in_place() {
    let mut play = Play::default();
    play.take(
        &json!({"k":"history","rows":[{"role":"assistant","toolUses":[
            {"tool":"Read","input":{"file_path":"old"},"isError":true,"text":"File missing"},
            {"tool":"Read","input":{"file_path":"new"},"pending":"read"}
        ]}]}),
    );
    let tools = play.tools();
    assert_eq!(tools[0].state, ToolState::Failed);
    assert!(
        matches!(&tools[0].detail, Some(ToolDetail::Output { text }) if text == "File missing")
    );
    assert!(tools[1].state.is_open());
    play.take(&json!({"k":"row","door":"tool-result","content":[
        {"type":"tool_result","tool_use_id":"read","content":[{"type":"text","text":"ok"}]}
    ]}));
    assert_eq!(play.tools().len(), 2);
    assert_eq!(play.tools()[1].state, ToolState::Done);
}

#[test]
fn claude_returns_pending_messages_when_rewinding_the_same_session() {
    let mut play = Play::new(Box::new(Claude::default()));
    play.take(&json!({"k":"hello","agent":"claude","session":"first"}));
    let handed = play
        .chat
        .queue("Before".to_owned(), None, Vec::new())
        .unwrap();
    assert_eq!(play.agent.commands(&mut play.chat).len(), 1);
    let pending = play
        .chat
        .queue("Next".to_owned(), None, Vec::new())
        .unwrap();
    play.take(&json!({"k":"hello","agent":"claude","session":"first","rewound":true}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    assert!(play.chat.queued().is_empty());
    assert_eq!(play.view.queued.len(), 2);
    for (row, id) in play.view.queued.iter().zip([handed, pending]) {
        assert_eq!(row.id, id);
        assert!(!play.agent.has(&id));
        assert!(row.refused.is_some());
        assert!(row.given.is_none());
    }
}

#[test]
fn claude_accepts_only_the_command_that_changed_sessions_when_its_receipt_is_late() {
    for (reason, command) in [("clear", "/clear"), ("resume", "/resume prior")] {
        let mut play = Play::new(Box::new(Claude::default()));
        play.take(&json!({"k":"hello","agent":"claude","session":"first"}));
        play.chat
            .queue(command.to_owned(), None, Vec::new())
            .unwrap();
        let sent = play.agent.commands(&mut play.chat);
        let n = &sent[0]["n"];
        play.chat
            .queue("Keep me here".to_owned(), None, Vec::new())
            .unwrap();
        play.take(&json!({"k":"end","reason":reason}));
        play.take(&json!({"k":"hello","agent":"claude","session":"second"}));
        play.take(&json!({"k":"did","n":n}));
        assert_eq!(play.view.queued.len(), 1);
        assert_eq!(play.view.queued[0].said, "Keep me here");
        assert!(play.view.queued[0].refused.is_some());
    }
}

#[test]
fn claude_waits_for_the_new_session_before_dispatching_work_after_resume() {
    let mut play = Play::new(Box::new(Claude::default()));
    play.take(&json!({"k":"hello","agent":"claude","session":"first"}));
    play.chat
        .queue("Before".to_owned(), None, Vec::new())
        .unwrap();
    play.take(&json!({"k":"end","reason":"resume"}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    play.take(&json!({"k":"hello","agent":"claude","session":"second"}));
    assert!(play.agent.commands(&mut play.chat).is_empty());
    assert!(play.view.queued[0].refused.is_some());
}

#[test]
fn claude_reports_api_tools_once_even_when_a_step_is_cut_short() {
    let mut play = Play::default();
    play.take(&json!({"k":"turn"}));
    play.take(&json!({"k":"step"}));
    play.take(&json!({"k":"text","block":0,"text":"I checked."}));
    let result = json!({"k":"stepEnd","serverTools":[
        {"id":"a","name":"advisor","finished":true},
        {"id":"b","name":"advisor","finished":false}
    ]});
    play.take(&result);
    play.take(&result);
    play.take(&json!({"k":"turnEnd","reason":"interrupted"}));
    assert_eq!(play.answers(), ["I checked."]);
    let tools = play.tools();
    assert_eq!(tools.len(), 2);
    assert_eq!(tools[0].name, "advisor");
    assert_eq!(tools[0].state, ToolState::Done);
    assert_eq!(tools[1].state, ToolState::Stopped);
    assert!(
        tools
            .iter()
            .all(|t| t.detail.is_none() && t.target.is_empty())
    );
}

#[tokio::test]
async fn handing_one_permission_back_to_claude_releases_only_its_waiter() {
    use super::super::room::Asked;
    let chat = ChatHandle::spawn("interrupt".into(), None, None, None);
    let (before, _) = split_at(record!("always"), "\"answer\"");
    let mut batch = vec![json!({"k":"hello","agent":"claude"})];
    batch.extend(events(&before));
    let first = batch.last().unwrap()["ask"].as_str().unwrap().to_owned();
    batch.push(json!({"k":"ask","ask":"other","tool":"Bash","input":{"command":"date"}}));
    assert!(report(&chat, "one", 1, batch).await);
    let mut viewer = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let shown = initial(&mut viewer).await;
    assert_eq!(shown.asks.len(), 2);
    let mut cancelled = wait_for_ask(&chat, "one", &first).await;
    let mut other = wait_for_ask(&chat, "one", "other").await;
    let release = json!({"k":"releaseAsk","ask":first});
    assert!(report(&chat, "one", 2, vec![release.clone(), release]).await);
    let remaining = snapshot(&chat).await;
    assert_eq!(remaining.asks, shown.asks[1..]);
    assert_eq!(remaining.state, ChatState::Asking);
    assert!(matches!(cancelled.try_recv(), Ok(Asked::Closed)));
    assert!(!remaining.items.iter().any(|item| matches!(&item.body,
        ChatBody::Tool { tool } if tool.state == ToolState::Asking)));
    for (index, question) in shown.asks.iter().enumerate() {
        send(
            &viewer,
            &ChatRequest::Answer {
                ask: question.id.clone(),
                answer: ChatAnswer::Allow,
            },
        )
        .await;
        accepted(
            &mut viewer,
            &message(&shown.destination, &question.id, "barrier"),
        )
        .await;
        if index == 0 {
            assert_eq!(snapshot(&chat).await.asks, remaining.asks);
        }
    }
    assert!(
        matches!(other.try_recv(), Ok(Asked::Decision(answer)) if answer["behavior"] == "allow")
    );
    assert!(matches!(
        wait_for_ask(&chat, "one", &first).await.await,
        Ok(Asked::Closed)
    ));
    assert_eq!(snapshot(&chat).await.state, ChatState::Working);
}

#[test]
fn claude_keeps_the_starting_prompt_identifiable_until_it_reads_or_returns_it() {
    let mut play = Play::default();
    play.take(&json!({"k": "hello", "agent": "claude"}));
    let first = play
        .chat
        .queue("first".to_owned(), Some(sam()), vec![])
        .unwrap();
    let second = play.chat.queue("second".to_owned(), None, vec![]).unwrap();
    let commands = play.agent.commands(&mut play.chat);
    assert_eq!(commands.len(), 2);
    assert!(play.chat.queued()[0].starting);
    assert!(!play.chat.queued()[1].starting);
    assert_eq!(play.chat.queued()[1].given, Some(ChatGiven::Step));
    assert!(play.chat.items().is_empty());

    play.take(&json!({"k":"turn"}));
    assert!(play.chat.queued()[0].starting);
    play.take(
        &json!({"k":"row", "door":"prompt", "origin":{"kind":"plugin","name":"kodosi","asUser":true},
        "uuid":"one", "content":[{"type":"text","text":"rewritten"},{"type":"image"},{"type":"text","text":"first"}]}),
    );
    assert_eq!(play.chat.items()[0].id, first);
    assert!(matches!(&play.chat.items()[0].body,
        ChatBody::Person { text, by, pictures, .. } if text == "rewritten\nfirst" && pictures.len() == 1 && *by == Some(sam())));
    assert_eq!(play.chat.queued()[0].id, second);
    assert!(!play.chat.queued()[0].starting);

    play.take(&json!({"k":"did", "n":commands[1]["n"], "drop":"the prompt was removed from the queue before it ran"}));
    assert_eq!(play.chat.queued()[0].given, None);
    assert_eq!(play.chat.items().len(), 1);
}

#[test]
fn retrying_a_returned_start_does_not_pass_a_prompt_that_claude_still_has() {
    let mut play = Play::default();
    play.take(&json!({"k":"hello","agent":"claude"}));
    for words in ["first", "second"] {
        play.chat.queue(words.to_owned(), None, vec![]);
    }
    let given = play.agent.commands(&mut play.chat);
    play.take(&json!({"k":"did", "n":given[0]["n"], "drop":"the prompt was removed from the queue before it ran"}));
    assert!(!play.chat.queued()[0].starting);
    assert_eq!(play.chat.queued()[0].given, None);

    play.agent.retry();
    let retried = play.agent.commands(&mut play.chat);
    assert_eq!(retried[0]["text"], "first");
    assert!(!play.chat.queued().iter().any(|entry| entry.starting));
    assert!(play.chat.items().is_empty());
}

#[test]
fn interleaved_reasoning_and_text_grow_once_each_per_update() {
    let mut chat = Chat::default();
    let a = chat.push(
        1,
        ChatBody::Reasoning {
            text: String::new(),
            live: true,
        },
    );
    let b = chat.push(
        2,
        ChatBody::Text {
            text: String::new(),
            live: true,
        },
    );
    chat.take();
    for _ in 0..20 {
        chat.write(&a, "α");
        chat.write(&b, "B");
    }
    let update = chat.take().unwrap();
    assert_eq!(update.changes.len(), 2);
    assert!(
        matches!(&update.changes[0], ChatChange::Text { id, text } if id == &a && text == &"α".repeat(20))
    );
    assert!(
        matches!(&update.changes[1], ChatChange::Text { id, text } if id == &b && text == &"B".repeat(20))
    );
    chat.write(&b, "!");
    chat.finish_text(&b);
    chat.finish_text(&b);
    let update = chat.take().unwrap();
    assert!(
        matches!(&update.changes[..], [ChatChange::Item {item}] if item.id == b &&
        matches!(&item.body, ChatBody::Text {text,live:false} if text == &("B".repeat(20)+"!")))
    );
}
