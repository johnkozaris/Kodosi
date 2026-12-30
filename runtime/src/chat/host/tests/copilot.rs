use super::*;
use crate::chat::{
    facts::ChatState,
    items::ChatBody,
    questions::ChatAnswer,
    steps::{ToolDetail, ToolState},
};

fn event(kind: &str, data: Value) -> Value {
    json!({"k":"event","type":kind,"data":data})
}

fn wrote(id: &str, text: &str) -> Value {
    json!({"k":"event","id":id,"type":"user.message","data":{"content":text}})
}

fn said(id: &str, text: &str) -> Value {
    event("assistant.message", json!({"messageId":id,"content":text}))
}

fn texts(sent: &[Value]) -> Vec<&str> {
    sent.iter()
        .filter_map(|sent| sent["text"].as_str())
        .collect()
}

/// Copilot has a conversation in its journal, with these calls in each turn.
pub(super) fn past(play: &mut Play, turns: &[[String; 5]]) {
    let mut events = Vec::new();
    for (turn, calls) in turns.iter().enumerate() {
        events.push(wrote(&format!("ask {turn}"), &format!("Ask {turn}")));
        for call in calls {
            let used = json!({"toolCallId":call,"toolName":"bash","arguments":{"command":call}});
            events.push(event("tool.execution_start", used));
            let gave = json!({"toolCallId":call,"success":true});
            events.push(event("tool.execution_complete", gave));
        }
        events.push(said(&format!("answer {turn}"), &format!("Answer {turn}")));
        events.push(event("session.idle", json!({})));
    }
    for part in events.chunks(40) {
        play.take(json!({"k":"history","events":part,"more":true}));
    }
    play.take(json!({"k":"history","events":[]}));
}

#[test]
fn copilot_hears_only_what_a_person_allowed() {
    let record = [record!("copilot/start"), record!("copilot/always")].concat();
    let play = Play::of("copilot", &record, &[ChatAnswer::Always]);
    let states = play
        .tools()
        .iter()
        .map(|tool| tool.state)
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [ToolState::Done, ToolState::Done],
        "the second call asks nothing"
    );

    let mut play = Play::new("copilot");
    play.take(event(
        "tool.execution_start",
        json!({
            "toolCallId":"a","toolName":"bash","arguments":{"command":"ls"}
        }),
    ));
    play.take(json!({"k":"ask","ask":"once","request":{
        "kind":"shell","toolCallId":"a","commands":[{"identifier":"ls"}]
    }}));
    assert_eq!(
        play.answer(&ChatAnswer::Always),
        None,
        "Copilot did not offer it"
    );
    assert_eq!(
        play.answer(&ChatAnswer::Allow),
        Some(json!({"kind":"approve-once"}))
    );
    play.take(event(
        "tool.execution_start",
        json!({"toolCallId":"b","toolName":"edit","arguments":{"path":"notes.txt"}}),
    ));
    play.take(json!({"k":"ask","ask":"edits","request":{
        "kind":"write","toolCallId":"b","fileName":"notes.txt","canOfferSessionApproval":true
    }}));
    assert_eq!(
        play.answer(&ChatAnswer::Always),
        Some(json!({"kind":"approve-for-session","approval":{"kind":"write"}}))
    );
    play.take(event(
        "tool.execution_start",
        json!({"toolCallId":"c","toolName":"shop-buy","mcpServerName":"shop","mcpToolName":"buy"}),
    ));
    play.take(json!({"k":"ask","ask":"tool","request":{
        "kind":"mcp","toolCallId":"c","serverName":"shop","toolName":"shop-buy"
    }}));
    assert_eq!(
        play.answer(&ChatAnswer::Always),
        Some(json!({"kind":"approve-for-session","approval":{
            "kind":"mcp","serverName":"shop","toolName":"buy"
        }}))
    );

    assert!(
        play.agent.change("/permissions allow-all").is_empty(),
        "it asks its own questions in the terminal"
    );
}

/// The model from before would answer them, and the next change would choose that one again.
#[test]
fn words_after_the_choice_of_a_model_wait_until_copilot_has_changed_it_or_not() {
    for (outcome, change) in [
        (json!({}), Change::Done),
        (json!({"refused":true}), Change::Refused),
        (json!({"error":"No such model"}), Change::Refused),
    ] {
        let mut play = Play::new("copilot");
        let changes = play.agent.change("/model gpt-6");
        assert_eq!(
            play.goes(changes),
            [json!({"do":"change","n":1,"text":"/model gpt-6"})]
        );
        assert!(play.says("Go on").is_empty());
        let mut compacts = json!({"trigger":"model_switch","compactionAttemptId":"one"});
        play.take(event("session.compaction_start", compacts.clone()));
        assert_eq!(play.view.state, ChatState::Working);
        compacts["success"] = true.into();
        play.take(event("session.compaction_complete", compacts));
        assert_eq!(play.agent.changed(), None);
        assert_eq!(play.got("Go on"), 0, "{outcome}");
        play.did(outcome);
        assert_eq!(play.agent.changed(), Some(change));
        assert_eq!(play.got("Go on"), 1);
    }
}

#[test]
fn a_message_that_copilot_gave_back_goes_after_the_stop_and_an_unsure_one_does_not() {
    let idle = || event("session.idle", json!({}));
    let back = || json!({"k":"did","n":1,"back":true});
    let stopped = || json!({"k":"did","stop":true});
    let late = || json!({"k":"did","stop":true,"timedOut":true});
    for (stops, events, goes) in [
        (true, vec![back(), stopped(), idle()], true),
        (true, vec![idle(), back(), stopped()], true),
        (true, vec![idle(), stopped()], false),
        (true, vec![idle(), late()], false),
        (true, vec![late(), idle()], false),
        (false, vec![event("abort", json!({})), idle()], false),
        (
            false,
            vec![event("session.error", json!({"message":"dropped"})), idle()],
            false,
        ),
    ] {
        let mut play = Play::new("copilot");
        play.take(event("assistant.turn_start", json!({"turnId":"t"})));
        assert_eq!(play.says("Also this")[0]["steer"], true);
        play.did(json!({}));
        if stops {
            assert_eq!(play.stop(), [json!({"do":"stop","back":[1]})]);
        }
        let sent = play.sent.len();
        for event in &events {
            play.take(event.clone());
        }
        assert_eq!(play.waiting(), [("Also this", !goes)], "{events:?}");
        let again = json!({"do":"prompt","n":2,"text":"Also this"});
        assert_eq!(
            play.sent[sent..],
            *goes.then_some(again).as_slice(),
            "{events:?}"
        );
    }
}

#[test]
fn messages_stay_behind_when_copilot_goes_back_in_its_conversation() {
    let mut play = Play::new("copilot");
    play.says("Kept");
    for event in [
        wrote("a", "Kept"),
        said("b", "First."),
        event("session.idle", json!({})),
    ] {
        play.take(event);
    }
    play.says("Withdrawn");
    play.says("Waits");
    play.take(json!({"k":"rewind"}));
    assert!(play.words().is_empty());
    assert_eq!(play.waiting(), [("Withdrawn", true), ("Waits", true)]);
    play.says("New");
    play.take(json!({"k":"history","more":true,"events":[wrote("a", "Kept")]}));
    assert_eq!(
        texts(&play.sent),
        ["Kept", "Withdrawn"],
        "the history is not there yet"
    );
    play.take(json!({"k":"history","events":[said("b", "First.")]}));
    play.take(wrote("a", "Kept"));
    assert_eq!(play.words(), ["Kept", "First.", "."]);
    assert!(matches!(&play.view.items[0].body, ChatBody::Person { by, .. } if *by == Some(sam())));
    assert_eq!(texts(&play.sent), ["Kept", "Withdrawn", "New"]);
    play.take(json!({"k":"did","n":play.sent[1]["n"],"error":"too late"}));
    play.take(wrote("c", "New"));
    assert_eq!(play.words(), ["Kept", "First.", ".", "New"]);
    assert_eq!(play.waiting(), [("Withdrawn", true), ("Waits", true)]);
}

#[test]
fn a_command_to_copilot_goes_once_and_the_next_message_waits_for_its_work() {
    let mut play = Play::new("copilot");
    let compact = json!({"do":"command","n":1,"text":"/compact keep the list"});
    assert_eq!(play.says("/compact keep the list"), [compact]);
    play.did(json!({}));
    assert!(play.waiting().is_empty());
    let compacts = json!({"trigger":"manual","compactionAttemptId":"one"});
    play.take(event("session.compaction_start", compacts));
    assert!(play.says("Later").is_empty());
    play.stop();
    play.take(json!({"k":"did","stop":true}));
    assert_eq!(play.command()["text"], "Later");
    play.take(wrote("a", "Later"));
    play.take(event("session.idle", json!({})));

    play.says("/env");
    play.did(json!({"said":"MCP servers: one"}));
    assert_eq!(play.words()[2..], ["/env", "MCP servers: one"]);
    assert!(play.waiting().is_empty());

    play.says("/picker");
    play.did(json!({"terminal":true}));
    let literal = play.writes("/review", true);
    assert_eq!(literal, [json!({"do":"prompt","n":5,"text":"/review"})]);
    play.loses();
    play.greets("first");
    assert_eq!(play.waiting(), [("/review", true), ("/picker", false)]);
    assert_eq!(play.sent.len(), 6, "only the stop was in between");
    play.greets("second");
    assert_eq!(
        play.waiting(),
        [("/review", true)],
        "the picker went with its conversation"
    );
}

#[test]
fn a_command_that_copilot_left_in_the_background_ends_with_what_it_printed() {
    let mut play = Play::new("copilot");
    let ran = |play: &Play| {
        let tool = play.tools()[0].clone();
        let Some(ToolDetail::Command {
            output, background, ..
        }) = tool.detail
        else {
            panic!("a command");
        };
        (tool.state, background, output)
    };
    play.take(wrote("a", "Build it"));
    let build = json!({"toolCallId":"b","toolName":"bash","arguments":{"command":"make"}});
    play.take(event("tool.execution_start", build));
    play.take(event(
        "tool.execution_complete",
        json!({"toolCallId":"b","success":true,"shell":"0","result":{
            "content":"<command started in background with shellId: 0>"
        }}),
    ));
    play.take(event("assistant.idle", json!({})));
    assert_eq!(ran(&play), (ToolState::Running, true, String::new()));
    let ended = json!({"kind":{"type":"shell_completed","shellId":"0","exitCode":2}});
    play.take(event("system.notification", ended));
    let read = json!({"toolCallId":"r","toolName":"read_bash","arguments":{"shellId":"0"}});
    play.take(event("tool.execution_start", read));
    play.take(event(
        "tool.execution_complete",
        json!({"toolCallId":"r","success":true,"shell":"0","result":{
            "content":"no rule\n<shellId: 0 completed with exit code 2>"
        }}),
    ));
    assert_eq!(ran(&play), (ToolState::Failed, false, "no rule".to_owned()));
}

/// Copilot writes the words of an answer down only in what it tells its model.
#[test]
fn what_a_person_answered_comes_back_from_the_record_of_copilot() {
    let call = |id: &str, name: &str, arguments: Value| {
        let start = json!({"toolCallId":id,"toolName":name,"arguments":arguments});
        event("tool.execution_start", start)
    };
    let ended = |id: &str, result: Value| {
        let end = json!({"toolCallId":id,"success":true,"result":result});
        event("tool.execution_complete", end)
    };
    let form = json!({"message":"Your pizza","requestedSchema":{"type":"object","properties":{
        "size":{"type":"string","title":"Size","enum":["small","large"]},
        "top":{"type":"string","title":"Topping","enum":["basil","olives"]}
    }}});
    let mut play = Play::new("copilot");
    play.take(json!({"k":"history","events":[
        wrote("a", "Make a folder"),
        call("a", "bash", json!({"command":"mkdir box"})),
        event("permission.completed", json!({"toolCallId":"a","result":{
            "kind":"denied-interactively-by-user","feedback":"Name it crate"
        }})),
        call("b", "ask_user", form),
        ended("b", json!({"detailedContent":"User responded:\nSize: large\nTopping: olives"})),
        call("c", "exit_plan_mode", json!({"summary":"One line"})),
        ended("c", json!({"content":"Plan not approved. User feedback:\n\nTwo lines\n\nPlease update the plan based on this feedback and try again."})),
    ]}));
    assert_eq!(
        play.words(),
        ["Make a folder", "Name it crate", "Two lines", "."]
    );
    let [step, question, plan] = &play.tools()[..] else {
        panic!("three steps");
    };
    assert_eq!(
        (step.state, question.state, plan.state),
        (ToolState::Denied, ToolState::Done, ToolState::Denied)
    );
    let Some(ToolDetail::Question { answers, .. }) = &question.detail else {
        panic!("a question");
    };
    assert_eq!(
        *answers,
        ["large", "olives"].map(crate::text::Text::verbatim)
    );
}

#[test]
fn the_words_that_copilot_streamed_stay_when_its_last_event_has_none() {
    let more = |id: &str, text: &str| {
        event(
            "assistant.message_delta",
            json!({"messageId":id,"deltaContent":text}),
        )
    };
    for last in [
        json!({"messageId":"a","content":"\n "}),
        json!({"messageId":"a"}),
    ] {
        let mut play = Play::new("copilot");
        play.take(more("a", "I found it."));
        play.take(event("assistant.message", last));
        play.take(more("a", "Late."));
        play.take(said("tool", ""));
        play.take(more("tool", "Late."));
        play.take(said("b", "Done."));
        assert_eq!(play.words(), ["I found it.", "Done."]);
    }
}

#[test]
fn copilot_reports_its_permissions_through_plan_mode() {
    use crate::agents::Permissions;
    let mut play = Play::new("copilot");
    play.take(json!({
        "k": "hello",
        "session": "s1",
        "model": "claude-haiku-5.5",
        "permissions": "allow-all",
        "mode": "interactive",
    }));
    assert_eq!(
        play.agent.runs(play.chat.facts()).permissions,
        Some(Permissions::Unrestricted)
    );
    play.take(event("session.mode_changed", json!({"newMode": "plan"})));
    assert_eq!(
        play.agent.runs(play.chat.facts()).permissions,
        Some(Permissions::Unrestricted),
        "plan mode does not hide the underlying permissions"
    );
    play.take(event(
        "session.permissions_changed",
        json!({"mode": "manual"}),
    ));
    assert_eq!(
        play.agent.runs(play.chat.facts()).permissions,
        Some(Permissions::Ask)
    );
}
