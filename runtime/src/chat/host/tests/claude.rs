use std::time::Duration;

use super::*;
use crate::{
    agents::{Agent, AgentSettings},
    chat::{
        facts::{ChatNow, ChatState},
        items::ChatBody,
        questions::{AskBody, ChatAnswer, PlanChoice},
        steps::{ToolKind, ToolState},
    },
};

fn texts(sent: &[Value]) -> Vec<&str> {
    let texts = sent.iter().map(|sent| sent["text"].as_str());
    texts.map(Option::unwrap_or_default).collect()
}

/// Claude has a conversation on record, with these calls in each turn.
pub(super) fn past(play: &mut Play, turns: &[[String; 5]]) {
    let row = |door: &str, block: Value| json!({"k":"row","door":door,"content":[block]});
    let rows = turns.iter().enumerate().map(|(turn, calls)| {
        let mut events = vec![json!({"k":"row","door":"prompt","said":format!("Ask {turn}")})];
        for call in calls {
            let used = json!({"type":"tool_use","id":call,"name":"Bash","input":{"command":call}});
            events.push(row("response", used));
            let gave = json!({"type":"tool_result","tool_use_id":call,"content":[]});
            events.push(row("tool-result", gave));
        }
        let answer = json!({"type":"text","text":format!("Answer {turn}")});
        events.push(row("response", answer));
        events.push(json!({"k":"turnEnd","reason":"answer"}));
        json!({"uuid":turn.to_string(),"events":events})
    });
    for rows in rows.collect::<Vec<_>>().chunks(20) {
        play.take(json!({"k":"history","rows":rows}));
    }
}

#[test]
fn claude_hears_its_own_offer_and_the_answers_that_a_person_gave() {
    let play = Play::of("claude", record!("claude/text"), &[]);
    assert_eq!(
        play.words(),
        ["Say hello in five words.", "Hello, nice to meet you!", "."]
    );

    let play = Play::of("claude", record!("claude/always"), &[ChatAnswer::Always]);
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

    let approval = ChatAnswer::Plan {
        choice: PlanChoice::Ask,
    };
    let refusal = ChatAnswer::Deny { text: None };
    let play = Play::of("claude", record!("claude/plan"), &[approval, refusal]);
    let [plan, write] = play.tools()[..] else {
        panic!("the plan and the refused file");
    };
    assert_eq!((plan.kind, plan.state), (ToolKind::Plan, ToolState::Done));
    assert_eq!(
        (write.kind, write.state),
        (ToolKind::Write, ToolState::Denied)
    );
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn the_table_of_the_context_takes_the_place_of_its_signs_and_of_no_answer() {
    let mut play = Play::new("claude");
    let row = |door: &str, words: &str| json!({"k":"row","door":door,"content":[{"type":"text","text":words}]});
    let signs =
        "<local-command-stdout> \u{1b}[1mContext usage\u{1b}[22m\n⛁ ⛁ ⛶</local-command-stdout>";
    play.take(row("command", signs));
    play.take(row("context", "## Context Usage\n\nfirst"));
    play.take(row("command", signs));
    play.take(row("response", "An answer"));
    for table in ["second", "third"] {
        play.take(row("context", &format!("## Context Usage\n\n{table}")));
    }
    assert_eq!(
        play.words(),
        [
            "## Context Usage\n\nfirst",
            "Context usage\n⛁ ⛁ ⛶",
            "An answer",
            "## Context Usage\n\nsecond",
            "## Context Usage\n\nthird",
        ]
    );
}

#[test]
fn a_claude_offer_never_grants_unlisted_rules_or_directories() {
    for suggestion in [
        json!({"type":"addRules","behavior":"allow","destination":"session","rules":[
            {"toolName":"Read","ruleContent":"./notes"},{"toolName":"Edit","ruleContent":"./other"}
        ]}),
        json!({"type":"addDirectories","destination":"session","directories":["/tmp/notes","/tmp/other"]}),
        json!({"type":"removeRules","destination":"session","rules":[]}),
    ] {
        let mut play = Play::new("claude");
        play.take(
            json!({"k":"ask","ask":"many","tool":"Read","input":{"file_path":"./notes"},
            "suggestions":[suggestion]}),
        );
        assert!(matches!(
            play.view.asks[0].body,
            AskBody::Permission { always: None, .. }
        ));
        assert_eq!(play.answer(&ChatAnswer::Always), None);
        assert_eq!(
            play.answer(&ChatAnswer::Allow),
            Some(json!({"behavior":"allow"}))
        );
    }
}

#[test]
fn claude_gets_no_yes_from_the_chat_that_it_would_not_hear_but_a_stop() {
    let mut play = Play::new("claude");
    play.take(json!({"k":"turn"}));
    play.take(json!({"k":"ask","ask":"a","terminal":true,"tool":"Write","input":{}}));
    assert_eq!(play.view.asks[0].body, AskBody::Terminal);
    assert_eq!(play.answer(&ChatAnswer::Allow), None);
    let (waits, mut decision) = oneshot::channel();
    play.chat.asks.wait("a", waits);
    assert!(play.stop().is_empty());
    assert_eq!(decision.try_recv().unwrap()["behavior"], "deny");
}

/// Claude says when it begins to compact. When it gives up, only the end of the command, the next step or the
/// end of the turn tells of it.
#[test]
fn what_waits_goes_out_after_claude_gave_up_a_compaction() {
    let over = json!({"k":"compact","phase":"over"});
    for (turn, end) in [
        (false, over),
        (true, json!({"k":"step"})),
        (true, json!({"k":"turnEnd","reason":"error"})),
    ] {
        let mut play = Play::new("claude");
        if turn {
            play.take(json!({"k":"turn"}));
        } else {
            play.says("/compact");
        }
        play.take(json!({"k":"compact","phase":"start"}));
        assert_eq!(play.view.now, Some(ChatNow::Compacting));
        assert!(play.says("Next").is_empty());
        play.take(end);
        assert_eq!(play.command()["text"], "Next");
        assert_ne!(play.view.now, Some(ChatNow::Compacting));
    }
}

#[test]
fn a_message_that_claude_gave_back_waits_and_one_that_it_may_have_does_not_go_again() {
    let did = |key: &str, words: &str| json!({"k":"did","n":1, key:words});
    let ends = || json!({"k":"end","reason":"prompt_input_exit"});
    let removed = "the prompt was removed from the queue before it ran";
    for (words, events, waits) in [
        ("Once", vec![did("drop", removed)], true),
        ("Once", vec![ends()], true),
        ("Once", vec![json!({"k":"did","n":1}), ends()], false),
        ("Once", vec![did("drop", "A hook refused it")], false),
        ("Once", vec![did("error", "Cannot submit")], false),
        ("/compact", vec![ends()], false),
        ("/compact", vec![did("drop", "A hook refused it")], false),
    ] {
        let mut play = Play::new("claude");
        assert_eq!(play.says(words).len(), 1);
        for event in &events {
            play.take(event.clone());
        }
        assert_eq!(play.waiting(), [(words, !waits)], "{events:?}");
        assert!(play.sends().is_empty(), "nothing goes out by itself");
        play.greets("first");
        play.says("Next");
        let expected: &[&str] = if waits { &[words, "Next"] } else { &["Next"] };
        assert_eq!(texts(&play.sent[1..]), expected, "{events:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_to_claude_is_read_when_its_own_row_comes_however_late() {
    let row = |door: &str, n: Option<u64>, uuid: &str, text: &str| {
        let wrapped = format!("The user sent a new message while you were working:\n{text}\n");
        json!({"k":"row","door":door,"n":n,"said":text,"origin":{"kind":"composer"},
            "uuid":uuid,"content":[{"type":"text","text":wrapped}]})
    };
    let minutes = |minutes| tokio::time::advance(Duration::from_mins(minutes));
    let mut play = Play::new("claude");
    play.take(json!({"k":"turn"}));
    play.says("Follow up");
    let id = play.view.queued[0].id.clone();
    minutes(3).await;
    play.did(json!({}));
    minutes(3).await;
    play.take(row("queue", Some(1), "queued", "Follow up"));
    play.take(row("prompt", None, "typed", "Follow up"));
    assert_eq!(
        play.waiting(),
        [("Follow up", false)],
        "somebody typed the same words, and the tool of this turn runs long"
    );
    for _ in 0..2 {
        play.take(row("prompt", Some(1), "read", "Follow up"));
    }
    assert_eq!(play.waiting(), []);
    assert_eq!(play.words(), ["Follow up", "Follow up"]);
    let read = &play.view.items[1];
    assert_eq!(read.id, id);
    assert!(matches!(&read.body, ChatBody::Person { by, .. } if *by == Some(sam())));

    play.take(json!({"k":"turnEnd","reason":"answer"}));
    play.says("Run once");
    play.did(json!({}));
    minutes(2).await;
    play.take(json!({"k":"measure"}));
    assert_eq!(
        play.waiting(),
        [("Run once", true)],
        "idle, and no row of it"
    );
    assert_eq!(texts(&play.says("Next")), ["Next"]);
    play.take(row("prompt", Some(2), "late", "Run once"));
    assert_eq!(play.waiting(), [("Next", false)]);
    assert_eq!(play.words(), ["Follow up", "Follow up", ".", "Run once"]);
}

#[test]
fn messages_stay_behind_when_claude_shows_another_conversation() {
    for (command, reason, session) in [
        ("", "", "first"),
        ("/clear", "clear", "second"),
        ("/resume prior", "resume", "second"),
        ("/branch", "resume", "second"),
    ] {
        let mut play = Play::new("claude");
        if !command.is_empty() {
            play.says(command);
        }
        let mut waiting = vec![("Before", true), ("Next", true)];
        play.says("Before");
        play.says("Next");
        let sent = play.sent.len();
        if !command.is_empty() {
            let shown = play.view.destination.clone();
            play.take(json!({"k":"end","reason":reason}));
            play.says("Between");
            waiting.push(("Between", true));
            assert_eq!(play.view.destination, shown, "until the next one is here");
        }
        play.take(
            json!({"k":"hello","agent":"claude","session":session,"rewound":command.is_empty()}),
        );
        play.take(json!({"k":"did","n":1}));
        assert_eq!(play.waiting(), waiting, "{command}");
        assert_eq!(play.sent.len(), sent, "{command}");
    }
}

#[test]
fn a_prompt_that_waits_goes_out_again_when_claude_comes_back_to_its_conversation() {
    let mut play = Play::new("claude");
    play.says("Before");
    play.take(json!({"k":"end","reason":"resume"}));
    play.greets("first");
    assert_eq!(texts(&play.sent), ["Before", "Before"]);
}

#[test]
fn claude_says_which_model_and_effort_somebody_chose_in_it_also_in_another_conversation() {
    let mut play = Play::new("claude");
    play.take(json!({"k":"hello","agent":"claude","session":"one","model":"claude-opus-5-6"}));
    let chosen = |play: &Play| {
        let typed = play.agent.typed();
        (typed.model, typed.effort)
    };
    assert_eq!(chosen(&play), (None, None), "it started so");
    play.take(json!({"k":"model","model":"claude-haiku-5-5","typed":"haiku"}));
    play.take(json!({"k":"effort","effort":"max"}));
    play.take(json!({"k":"end","reason":"resume"}));
    play.take(json!({"k":"hello","agent":"claude","session":"two","model":"claude-haiku-5-5"}));
    play.take(json!({"k":"model","model":"claude-sonnet-5-6"}));
    let now = (Some("haiku".to_owned()), Some("max".to_owned()));
    assert_eq!(chosen(&play), now, "Claude itself went to Sonnet");
    play.take(json!({"k":"effort","effort":"auto"}));
    let started = AgentSettings {
        effort: Some("high".to_owned()),
        ..AgentSettings::default()
    };
    let runs = play.agent.runs(play.chat.facts());
    assert_eq!(started.ran(Agent::Claude, &runs).effort, None);
    assert_eq!(play.chat.facts().effort, None);
    play.agent.relinked();
    assert_eq!(chosen(&play), (None, None), "another Claude runs there");
}

#[test]
fn an_earlier_row_of_claude_says_the_same_as_a_new_one_and_only_once() {
    let refused = "The user doesn't want to proceed with this tool use. The tool use was rejected \
        (eg. if it was a file edit, the new_string was NOT written to the file). To tell you how to \
        proceed, the user said:\nSay pear.";
    let row = |door: &str, block: Value| json!({"k":"row","door":door,"content":[block]});
    let rows = [
        vec![json!({"k":"row","door":"prompt","said":"Make a file","content":[]})],
        vec![row(
            "response",
            json!({"type":"tool_use","id":"write","name":"Write","input":{"file_path":"a"}}),
        )],
        vec![
            json!({"k":"decided","id":"write","decision":"reject"}),
            row(
                "tool-result",
                json!({"type":"tool_result","tool_use_id":"write","is_error":true,
                "content":[{"type":"text","text":refused}]}),
            ),
        ],
        vec![row("response", json!({"type":"text","text":"pear"}))],
        vec![json!({"k":"turnEnd","reason":"answer","ms":7})],
        vec![
            json!({"k":"row","door":"prompt","said":"<system-reminder>","content":[],"unsigned":true}),
        ],
    ];
    let mut new = Play::new("claude");
    for event in rows.iter().flatten() {
        new.take(event.clone());
    }
    assert_eq!(new.words(), ["Make a file", "Say pear.", "pear", "."]);
    assert_eq!(new.tools()[0].state, ToolState::Denied);

    let groups = rows.iter().enumerate();
    let groups = groups.map(|(uuid, events)| json!({"uuid":uuid.to_string(),"events":events}));
    let history = json!({"k":"history","rows":groups.collect::<Vec<_>>()});
    let mut earlier = Play::new("claude");
    for _ in 0..2 {
        earlier.take(history.clone());
        let bodies = |play: &Play| {
            let items = play.view.items.iter();
            items.map(|item| item.body.clone()).collect::<Vec<_>>()
        };
        assert_eq!(bodies(&earlier), bodies(&new));
    }
}
