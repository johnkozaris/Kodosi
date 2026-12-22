use serde_json::{Value, json};

use uuid::{NoContext, Timestamp, Uuid};

use super::{
    adapters::{Adapter, Event},
    store::Marks,
};
use crate::agents::Agent;

#[test]
fn preparing_a_workspace_preserves_user_instructions() {
    let dir = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(dir.path())
        .unwrap()
        .join(".kodosi")
        .join("dosi");
    super::folder::prepare(&root, &super::PerFile::default()).unwrap();
    let edits = [
        (
            "AGENTS.md",
            "# My workspace\n\n# Kodosi CLI reference for Dosi\n",
        ),
        ("CLAUDE.md", "@AGENTS.md\nCustom Claude note.\n"),
        ("watching.md", "Follow the release.\n"),
    ];
    for (file, text) in edits {
        std::fs::write(root.join(file), text).unwrap();
    }
    super::folder::prepare(&root, &super::PerFile::default()).unwrap();
    for (file, text) in edits {
        assert_eq!(std::fs::read_to_string(root.join(file)).unwrap(), text);
    }
}

mod history;
#[cfg(unix)]
mod turns;

fn first_line(launch: &super::adapters::Launch) -> Value {
    let super::process::Input::Lines(Some(line)) = &launch.input else {
        panic!("the agent gets a line at once");
    };
    serde_json::from_str(line).unwrap()
}

fn parse(agent: Agent, lines: &[Value]) -> Vec<Event> {
    let mut adapter = Adapter::new(agent).unwrap();
    lines
        .iter()
        .flat_map(|line| adapter.parse(&line.to_string()))
        .collect()
}

#[test]
fn claude_api_failure_is_not_an_answer_and_survives_a_missing_result() {
    let failure = json!({"type":"assistant","is_api_error_message":true,"error":"authentication_failed",
        "message":{"content":[{"type":"text","text":"Not logged in · Please run /login"}]}});
    for final_result in [false, true] {
        let mut adapter = Adapter::new(Agent::Claude).unwrap();
        let mut events = adapter.parse(&failure.to_string());
        if final_result {
            events.extend(adapter.parse(
                r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#,
            ));
        }
        let told = adapter.problem().map(|problem| Event::TurnEnd {
            failed: true,
            message: Some(problem),
        });
        events.extend(told);
        assert_eq!(
            events,
            [Event::TurnEnd {
                failed: true,
                message: Some("Not logged in · Please run /login".to_owned()),
            }]
        );
    }
}

#[test]
fn claude_streams_one_text_block_and_ends_the_turn() {
    let events = parse(
        Agent::Claude,
        &[
            json!({"type":"system","subtype":"init","session_id":"s1"}),
            json!({"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}),
            json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}}),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Look first."}}}),
            json!({"type":"assistant","message":{"id":"m1","content":[{"type":"thinking","thinking":"Look first."}]}}),
            json!({"type":"stream_event","event":{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}}),
            json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Two "}}}),
            json!({"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"Two need you."}]}}),
            json!({"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"kodosi session list"}}]}}),
            json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":"api"}],"is_error":false}]}}),
            json!({"type":"control_request","request_id":"r1","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"ls"}}}),
            json!({"type":"result","subtype":"success","is_error":true,"result":"Please run /login"}),
        ],
    );
    assert_eq!(events[0], Event::Conversation("s1".to_owned()));
    assert_eq!(
        events[1],
        Event::ReasoningDelta {
            block: "m1:0".to_owned(),
            text: "Look first.".to_owned()
        }
    );
    assert_eq!(
        events[2],
        Event::ReasoningDone {
            block: "m1:0".to_owned(),
            text: "Look first.".to_owned()
        }
    );
    assert_eq!(
        events[4],
        Event::TextDone {
            block: "m1:1".to_owned(),
            text: "Two need you.".to_owned()
        }
    );
    assert!(
        matches!(&events[5], Event::ToolStart { id, name, .. } if id == "t1" && name == "Bash")
    );
    assert_eq!(
        events[6],
        Event::ToolEnd {
            id: "t1".to_owned(),
            failed: false,
            output: "api".to_owned()
        }
    );
    let Event::Reply(reply) = &events[7] else {
        panic!("a permission request gets an answer");
    };
    let reply: Value = serde_json::from_str(reply).unwrap();
    assert_eq!(reply["response"]["request_id"], "r1");
    assert_eq!(reply["response"]["response"]["behavior"], "allow");
    assert_eq!(
        events[8],
        Event::TurnEnd {
            failed: true,
            message: Some("Please run /login".to_owned())
        }
    );
}

#[test]
fn codex_items_become_tools_and_text_and_an_unfinished_turn_fails() {
    let mut adapter = Adapter::new(Agent::Codex).unwrap();
    let events = [
        json!({"type":"thread.started","thread_id":"th1"}),
        json!({"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"/bin/zsh -lc 'kodosi session read api'","status":"in_progress"}}),
        json!({"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"/bin/zsh -lc 'kodosi session read api'","aggregated_output":"$ ","exit_code":0,"status":"completed"}}),
        json!({"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"api waits."}}),
        json!({"type":"error","message":"stream disconnected"}),
    ]
    .iter()
    .flat_map(|line| adapter.parse(&line.to_string()))
    .collect::<Vec<_>>();
    assert_eq!(events[0], Event::Conversation("th1".to_owned()));
    assert!(
        matches!(&events[1], Event::ToolStart { input, .. } if input["command"] == "kodosi session read api")
    );
    assert!(matches!(&events[2], Event::ToolEnd { failed: false, .. }));
    assert!(matches!(&events[3], Event::TextDone { text, .. } if text == "api waits."));
    assert_eq!(adapter.problem().as_deref(), Some("stream disconnected"));
}

#[test]
fn a_spoken_reply_loses_its_cues_and_no_other_word() {
    use super::{DosiBody, DosiVoice, conversation::Conversation, engine::Writing};

    let literal = "[warm](https://example.org) `[serious]` `` [warm] `` [1] [cur";
    for (voice, written, shown) in [
        (
            DosiVoice::Soniox,
            " [Excited] [warm] Ναι! [curious] 好。[SERIOUS]「好！」",
            "Ναι! 好。「好！」",
        ),
        (DosiVoice::Soniox, literal, literal),
        (DosiVoice::Local, "[excited] literal", "[excited] literal"),
    ] {
        let mut chat = Conversation::begun("chat".into());
        let mut writing = Writing::new("spoken".into(), Some(voice));
        for letter in written.chars() {
            writing.stream(&mut chat, "one", &letter.to_string(), false);
        }
        let settled = writing.settle(&mut chat, false);
        assert!(matches!(&settled[0].body, DosiBody::Text { text, .. } if text == shown));
    }
}

#[test]
fn copilot_jsonrpc_handles_setup_retries_streaming_tools_permissions_and_abort() {
    let dir = std::path::Path::new("/tmp/dosi");
    let choice = super::adapters::Choice {
        conversation: Some("conv-cp"),
        resume: false,
        model: Some("claude-haiku-4.5"),
        effort: Some("low"),
        system_prompt: "You are Dosi.",
        directory: dir,
    };
    for result in [
        json!({}),
        json!({"sessionId": " "}),
        json!({"sessionId": null}),
    ] {
        let mut adapter = Adapter::new(Agent::Copilot).unwrap();
        let launch = adapter.launch(&choice, Some("Check api"));
        let setup = first_line(&launch);
        let response = json!({"jsonrpc":"2.0", "id":setup["id"], "result":result});
        assert!(matches!(
            adapter.parse(&response.to_string()).as_slice(),
            [Event::TurnEnd { failed: true, .. }]
        ));
    }
    let mut adapter = Adapter::new(Agent::Copilot).unwrap();
    let launch = adapter.launch(&choice, Some("Check api"));
    assert_eq!(launch.framing, super::process::Framing::ContentLength);
    let setup = first_line(&launch);
    assert_eq!(setup["method"], "session.create");
    assert_eq!(setup["params"]["reasoningEffort"], "low");

    let retry = adapter.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": setup["id"],
            "error": {"code": -32603, "message": "Model does not support reasoning effort configuration"}
        })
        .to_string(),
    );
    let [Event::Reply(retry_req)] = retry.as_slice() else {
        panic!("expected retry reply, got {retry:?}");
    };
    let retry_req: Value = serde_json::from_str(retry_req).unwrap();
    assert_eq!(retry_req["method"], "session.create");
    assert!(retry_req["params"].get("reasoningEffort").is_none());

    let created = adapter.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": retry_req["id"],
            "result": {"sessionId": "conv-cp"}
        })
        .to_string(),
    );
    assert_eq!(created[0], Event::Conversation("conv-cp".to_owned()));
    let Event::Reply(send_req) = &created[1] else {
        panic!("expected session.send reply");
    };
    let send_req: Value = serde_json::from_str(send_req).unwrap();
    assert_eq!(send_req["method"], "session.send");
    assert_eq!(send_req["params"]["prompt"], "Check api");

    for event in [
        json!({"type":"assistant.message","agentId":"helper","data":{"messageId":"x","content":"helper"}}),
        json!({"type":"session.idle","agentId":"helper","data":{}}),
        json!({"type":"assistant.message_delta","data":{"messageId":"x","deltaContent":"draft","fusion":{"fusionId":"f","phaseId":"p"}}}),
        json!({"type":"assistant.reasoning_delta","data":{"reasoningId":"x","deltaContent":"draft","fusion":{"fusionId":"f","phaseId":"p"}}}),
        json!({"type":"assistant.reasoning","data":{"reasoningId":"x","content":"unused","fusion":{"fusionId":"f","phaseId":"p"}}}),
    ] {
        let line = json!({"method":"session.event","params":{"sessionId":"conv-cp","event":event}});
        assert!(adapter.parse(&line.to_string()).is_empty());
    }

    let events = [
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning","data":{"reasoningId":"r-empty","content":""}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning_delta","data":{"reasoningId":"m1","deltaContent":"Checking"}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.reasoning","data":{"reasoningId":"m1","content":"Checking api"}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"tool.execution_start","data":{"toolCallId":"t1","toolName":"bash","arguments":{"command":"kodosi show report.html"}}}}}),
        json!({"jsonrpc":"2.0","id":99,"method":"permission.request","params":{"kind":"shell"}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"tool.execution_complete","data":{"toolCallId":"t1","success":true,"result":{"content":"shown"}}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.message_delta","data":{"messageId":"m1","deltaContent":"All ","fusion":{"fusionId":"f","phaseId":"p","commitId":"chosen"}}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"assistant.message","data":{"messageId":"m1","content":"All good."}}}}),
        json!({"jsonrpc":"2.0","method":"session.event","params":{"sessionId":"conv-cp","event":{"type":"session.idle","data":{}}}}),
    ]
    .iter()
    .flat_map(|line| adapter.parse(&line.to_string()))
    .collect::<Vec<_>>();

    assert_eq!(
        events[0],
        Event::ReasoningDelta {
            block: "summary:m1".to_owned(),
            text: "Checking".to_owned()
        }
    );
    assert_eq!(
        events[1],
        Event::ReasoningDone {
            block: "summary:m1".to_owned(),
            text: "Checking api".to_owned()
        }
    );
    assert!(
        matches!(&events[2], Event::ToolStart { id, name, .. } if id == "t1" && name == "bash")
    );
    let Event::Reply(perm) = &events[3] else {
        panic!("expected permission approval reply");
    };
    let perm: Value = serde_json::from_str(perm).unwrap();
    assert_eq!(perm["id"], 99);
    assert_eq!(perm["result"]["kind"], "approved");
    assert_eq!(
        events[4],
        Event::ToolEnd {
            id: "t1".to_owned(),
            failed: false,
            output: "shown".to_owned()
        }
    );
    assert_eq!(
        events[5],
        Event::TextDelta {
            block: "message:m1".to_owned(),
            text: "All ".to_owned()
        }
    );
    assert_eq!(
        events[6],
        Event::TextDone {
            block: "message:m1".to_owned(),
            text: "All good.".to_owned()
        }
    );
    assert_eq!(
        events[7],
        Event::TurnEnd {
            failed: false,
            message: None
        }
    );

    let abort: Value = serde_json::from_str(&adapter.interrupt().unwrap()).unwrap();
    assert_eq!(abort["method"], "session.abort");
    assert_eq!(abort["params"]["sessionId"], "conv-cp");

    let mut resuming = Adapter::new(Agent::Copilot).unwrap();
    let resume_choice = super::adapters::Choice {
        resume: true,
        ..choice
    };
    let resume_launch = resuming.launch(&resume_choice, Some("hi"));
    let resume_req = first_line(&resume_launch);
    assert_eq!(resume_req["method"], "session.resume");
    let missing = resuming.parse(
        &json!({
            "jsonrpc": "2.0",
            "id": resume_req["id"],
            "error": {"code": -32603, "message": "Session not found: conv-cp"}
        })
        .to_string(),
    );
    assert_eq!(missing, vec![Event::SessionMissing]);
}

#[test]
fn a_shown_file_is_named_by_its_real_path_like_on_the_canvas() {
    use super::receipt::{Shown, command_receipt};
    let folder = tempfile::tempdir().unwrap();
    let real = kodosi_os::fs::canonicalize(folder.path()).unwrap();
    std::fs::create_dir(real.join("notes")).unwrap();
    std::fs::write(real.join("page.html"), "").unwrap();
    let command = "kodosi show notes/../page.html";
    let Shown::Receipt(receipt) = command_receipt(folder.path(), command, None) else {
        panic!("{command} has no step");
    };
    assert_eq!(
        receipt.target.unwrap().canvas.unwrap().key,
        real.join("page.html").to_string_lossy()
    );
}

#[test]
fn the_step_for_the_browser_tells_nothing_that_the_agent_typed_or_sent() {
    use super::receipt::{Shown, command_receipt};
    for (command, target, summary) in [
        (
            "kodosi browser open https://example.com/private?code=secret",
            "https://example.com",
            None,
        ),
        (
            "kodosi browser --headers secret fill @e3 private",
            "browser",
            Some("fill"),
        ),
        (
            "kodosi browser batch 'type @e2 private'",
            "browser",
            Some("batch"),
        ),
        ("kodosi browser eval 'private()'", "browser", Some("eval")),
    ] {
        let Shown::Receipt(receipt) = command_receipt(std::path::Path::new(""), command, None)
        else {
            panic!("{command} has no step");
        };
        assert_eq!(receipt.target.unwrap().value, target);
        assert_eq!(receipt.text.as_deref(), summary);
    }
}

#[test]
fn marks_keep_old_turns_settled_after_they_let_their_ids_go() {
    let mut marks = Marks::default();
    let hour_ahead = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 3600;
    let ahead = Uuid::new_v7(Timestamp::from_unix(NoContext, hour_ahead, 0)).to_string();
    marks.settle(&ahead);
    let waiting = Uuid::now_v7().to_string();
    let turns = (0..1100)
        .map(|_| Uuid::now_v7().to_string())
        .collect::<Vec<_>>();
    for turn in &turns {
        marks.settle(turn);
        marks.trim(Some(&waiting));
    }
    assert!(!marks.settled(&waiting));
    marks.trim(None);
    assert!(turns.iter().all(|turn| marks.settled(turn)));
    assert!(!marks.settled(&Uuid::now_v7().to_string()));
}
