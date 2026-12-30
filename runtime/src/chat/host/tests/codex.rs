use super::*;
use crate::chat::{
    facts::ChatState,
    items::ChatBody,
    questions::{AskAlways, AskBody, ChatAnswer, PlanChoice},
    steps::{ToolDetail, ToolKind, ToolState},
};

fn said(id: &str, text: &str) -> Value {
    json!({"id":id,"type":"agentMessage","text":text})
}

fn wrote(id: &str, text: &str) -> Value {
    json!({"id":id,"type":"userMessage","content":[{"type":"text","text":text}]})
}

fn turn(id: &str, status: &str, items: &[Value]) -> Value {
    json!({"id":id,"status":status,"items":items})
}

/// Codex has a conversation with these calls in each turn, and gives it out by pages from its end.
pub(super) fn past(play: &mut Play, turns: &[[String; 5]]) {
    let turns = turns.iter().enumerate().rev().map(|(n, calls)| {
        let mut items = vec![wrote(&format!("ask {n}"), &format!("Ask {n}"))];
        items.extend(calls.iter().map(
            |call| json!({"id":call,"type":"commandExecution","command":call,"status":"completed"}),
        ));
        items.push(said(&format!("answer {n}"), &format!("Answer {n}")));
        turn(&format!("turn {n}"), "completed", &items)
    });
    let turns = turns.collect::<Vec<_>>();
    play.take(json!({"k":"note","m":"thread/started","p":{"thread":{
        "id":"long", "ephemeral":false, "cwd":"/home/sam/shop", "model":"small"
    }}}));
    play.reply("thread/resume", json!({}));
    for (page, turns) in turns.chunks(20).enumerate() {
        play.reply(
            "thread/turns/list",
            json!({"data":turns,"nextCursor":format!("page {page}")}),
        );
    }
}

/// The chat opens while a turn runs, and waits for the history of the conversation.
fn joining() -> Play {
    let mut play = Play::alone("codex");
    play.take(json!({"k":"hello","agent":"codex"}));
    play.take(json!({"k":"note","m":"thread/started","p":{"thread":{
        "id":"first", "ephemeral":false, "model":"small"
    }}}));
    play.reply(
        "thread/resume",
        json!({"thread":{"status":{"type":"active"}},"collaborationMode":{"mode":"plan"}}),
    );
    play
}

fn calls(play: &Play, method: &str) -> Vec<Value> {
    let calls = play.sent.iter().filter(|call| call["m"] == method);
    calls.map(|call| call["p"].clone()).collect()
}

#[test]
fn codex_hears_the_answers_and_the_stop_of_a_person() {
    let first = [record!("codex/start"), record!("codex/first")].concat();
    for (record, answer) in [
        (record!("codex/edit"), ChatAnswer::Allow),
        (record!("codex/session"), ChatAnswer::Always),
    ] {
        let play = Play::of("codex", &(first.clone() + record), &[answer]);
        let tools = play.tools();
        let edit = tools.last().expect("the change");
        assert_eq!((edit.kind, edit.state), (ToolKind::Edit, ToolState::Done));
        assert_eq!(edit.target, "notes.md");
    }

    let printed = lines(record!("codex/stop"))
        .position(|line| line["m"] == "item/commandExecution/outputDelta")
        .expect("the command prints");
    let (runs, ends) = record!("codex/stop").split_at(
        record!("codex/stop")
            .lines()
            .take(printed + 1)
            .map(|line| line.len() + 1)
            .sum(),
    );
    let mut play = Play::of("codex", &(first + runs), &[]);
    play.stop();
    assert_eq!(calls(&play, "turn/interrupt")[0]["turnId"], "turn10");
    play.more(ends, &[]);
    let ended = calls(&play, "thread/backgroundTerminals/terminate");
    assert_eq!(ended.len(), 1, "the command that Codex lets run ends too");
    assert_eq!(ended[0]["processId"], "process6");
    assert_eq!(play.tools().last().unwrap().state, ToolState::Stopped);
    assert_eq!(play.words().last(), Some(&"stopped"));
}

#[test]
fn a_permission_of_codex_covers_the_command_that_it_asks_for_and_lasts_as_offered() {
    let amendment =
        json!({"acceptWithExecpolicyAmendment":{"execpolicy_amendment":["cargo","check"]}});
    let forever = json!("acceptForSession");
    for (offered, chosen, label, session) in [
        (
            vec![&amendment, &forever],
            &forever,
            "cargo check --all",
            true,
        ),
        (vec![&amendment], &amendment, "cargo check", false),
    ] {
        let mut play = Play::new("codex");
        play.note("item/started", json!({"item":{
            "type":"commandExecution","id":"job","command":"cat ./stamp.txt","status":"inProgress"
        }}));
        let mut request = json!({"k":"request","m":"item/commandExecution/requestApproval","id":7,"p":{
            "threadId":"first","itemId":"job","command":"/bin/zsh -lc 'cargo check --all'",
            "availableDecisions":["cancel"]
        }});
        play.take(request.clone());
        assert_eq!(play.view.asks[0].body, AskBody::Terminal);
        let mut decisions = vec![json!("accept"), json!("cancel")];
        decisions.extend(offered.into_iter().cloned());
        request["p"]["availableDecisions"] = json!(decisions);
        request["p"]["networkApprovalContext"] = json!({"host":"example.org","protocol":"https"});
        play.take(request.clone());
        assert_eq!(play.view.asks[0].body, AskBody::Terminal);
        request["p"]["networkApprovalContext"] = Value::Null;
        play.take(request);
        let AskBody::Permission { tool, always, .. } = &play.view.asks[0].body else {
            panic!("a permission");
        };
        assert!(
            matches!(&tool.detail, Some(ToolDetail::Command { command, .. }) if command == "cargo check --all")
        );
        assert_eq!(*always, AskAlways::rule(label.into(), session));
        let hears = play.answer(&ChatAnswer::Always);
        assert_eq!(hears, Some(json!({"decision":chosen})));
    }
}

#[test]
fn a_permission_of_codex_leaves_out_its_own_shell_and_no_other() {
    for (asked, shown) in [
        ("/bin/zsh -lc 'rm -r build'", "rm -r build"),
        (
            r#"/bin/zsh -lc "bash -c 'rm -r build'""#,
            "bash -c 'rm -r build'",
        ),
        ("/tmp/zsh -lc 'rm -r build'", "/tmp/zsh -lc 'rm -r build'"),
        ("/bin/../tmp/zsh -lc ls", "/bin/../tmp/zsh -lc ls"),
    ] {
        let mut play = Play::new("codex");
        play.note(
            "item/started",
            json!({"item":{
                "type":"commandExecution","id":"job","command":asked,"status":"inProgress"
            }}),
        );
        play.take(
            json!({"k":"request","m":"item/commandExecution/requestApproval","id":7,"p":{
                "threadId":"first","itemId":"job","command":asked
            }}),
        );
        let AskBody::Permission { tool, .. } = &play.view.asks[0].body else {
            panic!("a permission");
        };
        for tool in [&**tool, play.tools()[0]] {
            assert_eq!(tool.detail, Some(ToolDetail::command(shown)));
        }
    }
}

#[test]
fn a_question_of_codex_closes_only_under_its_own_name() {
    let mut play = Play::new("codex");
    for id in [json!(7), json!("7")] {
        play.take(
            json!({"k":"request","m":"item/tool/requestUserInput","id":id,"p":{
                "threadId":"first","questions":[{"id":"q","question":"Which file?","options":[{"label":"a.txt"}]}]
            }}),
        );
    }
    let second = play.view.asks[1].clone();
    play.note("serverRequest/resolved", json!({"requestId":7}));
    assert_eq!(play.view.asks, [second]);
    let answer = ChatAnswer::Answers {
        answers: vec![vec![crate::chat::questions::ChatPick::Option(0)]],
    };
    let hears = play.answer(&answer);
    assert_eq!(hears, Some(json!({"answers":{"q":{"answers":["a.txt"]}}})));
}

#[test]
fn messages_to_codex_go_to_the_conversation_that_the_person_sees() {
    let loaded = |ids: Value| {
        let mut play = Play::alone("codex");
        play.take(json!({"k":"hello","agent":"codex"}));
        play.reply("thread/loaded/list", json!({"data":ids}));
        play
    };
    let root = |id: &str| json!({"thread":{"id":id,"ephemeral":false}});

    let mut play = loaded(json!(["old", "current"]));
    for id in ["old", "current"] {
        play.reply("thread/read", root(id));
        assert_eq!(play.agent.conversation(), None, "nobody chose one");
    }
    play.opens("current");
    assert_eq!(play.agent.conversation(), Some("current"));

    let mut play = loaded(json!(["current", "gone"]));
    play.reply("thread/read", root("current"));
    play.fail("thread/read", "thread not loaded");
    assert_eq!(play.agent.conversation(), Some("current"));

    let mut play = Play::new("codex");
    let active = |id: &str| {
        json!({"k":"note","m":"thread/status/changed","p":{
            "threadId":id,"status":{"type":"active"}
        }})
    };
    for id in ["earlier", "later", "helper"] {
        play.take(active(id));
    }
    play.open.reverse();
    let helper = json!({"thread":{"id":"helper","ephemeral":false,"parentThreadId":"later"}});
    for thread in [helper, root("later"), root("earlier")] {
        play.reply("thread/read", thread);
    }
    assert_eq!(play.agent.conversation(), Some("later"));

    play.take(active("overtaken"));
    play.take(
        json!({"k":"request","m":"item/tool/requestUserInput","id":1,"p":{
            "threadId":"later","questions":[{"id":"q","question":"Which file?"}]
        }}),
    );
    play.says("For the later one");
    play.opens("newest");
    play.reply("thread/read", root("overtaken"));
    assert_eq!(play.agent.conversation(), Some("newest"));
    assert_eq!(play.waiting(), [("For the later one", true)]);
    assert!(calls(&play, "turn/start").is_empty());
}

#[test]
fn a_reverted_conversation_keeps_nothing_of_what_was_withdrawn() {
    let mut play = Play::new("codex");
    play.says("Continue");
    let kept = turn(
        "one",
        "completed",
        &[wrote("a", "Continue"), said("b", "Kept.")],
    );
    let withdrawn = turn("two", "completed", &[said("c", "Withdrawn.")]);
    play.note(
        "item/completed",
        json!({"turnId":"one","item":kept["items"][0]}),
    );
    for turn in [&kept, &withdrawn] {
        play.note("turn/completed", json!({"turn":turn}));
    }
    assert_eq!(play.words(), ["Continue", "Kept.", ".", "Withdrawn.", "."]);
    play.note("turn/started", json!({"turn":{"id":"three"}}));
    play.says("For the withdrawn turn");

    play.note("thread/reverted", json!({}));
    play.note(
        "item/completed",
        json!({"turnId":"three","item":said("late", "Withdrawn.")}),
    );
    play.note(
        "turn/completed",
        json!({"turn":turn("three", "interrupted", &[])}),
    );
    assert!(play.words().is_empty());
    assert_eq!(play.waiting(), [("For the withdrawn turn", true)]);
    assert_eq!(play.view.state, ChatState::Idle);
    play.reply("thread/turns/list", json!({"data":[kept]}));
    assert_eq!(play.words(), ["Continue", "Kept.", "."]);
    assert!(matches!(&play.view.items[0].body, ChatBody::Person { by, .. } if *by == Some(sam())));
}

#[test]
fn a_message_goes_into_the_running_turn_of_codex_or_starts_the_next_one() {
    for (accepted, ended, waits, then) in [
        (true, false, true, None),
        (true, true, false, None),
        (false, false, true, Some("turn/start")),
        (false, true, true, Some("turn/steer")),
    ] {
        let mut play = Play::new("codex");
        play.note("turn/started", json!({"turn":{"id":"one"}}));
        play.says("More detail");
        assert_eq!(calls(&play, "turn/steer")[0]["expectedTurnId"], "one");
        if ended {
            play.note(
                "turn/completed",
                json!({"turn":turn("one", "completed", &[])}),
            );
            play.note("turn/started", json!({"turn":{"id":"two"}}));
        }
        if accepted {
            play.reply("turn/steer", json!({"turnId":"one"}));
        } else {
            play.fail("turn/steer", "no active turn to steer");
        }
        assert_eq!(!play.waiting().is_empty(), waits, "{accepted} {ended}");
        if accepted && !ended {
            play.note(
                "item/completed",
                json!({"turnId":"one","item":wrote("a", "More detail")}),
            );
            assert_eq!(play.words(), ["More detail"]);
        } else if !ended {
            assert_eq!(
                play.command()["m"],
                "turn/steer",
                "this turn takes no messages"
            );
            play.note(
                "turn/completed",
                json!({"turn":turn("one", "completed", &[])}),
            );
        }
        let again = play
            .sent
            .iter()
            .filter(|call| json_of(call).contains("More detail"))
            .skip(1);
        let again = again.map(|call| call["m"].as_str()).collect::<Vec<_>>();
        assert_eq!(again, then.map(Some).into_iter().collect::<Vec<_>>());
    }
}

#[test]
fn a_command_to_codex_runs_once_and_a_refused_one_does_not_go_again() {
    let mut play = Play::new("codex");
    play.says("/rename Two words");
    let renamed = calls(&play, "thread/name/set");
    assert_eq!(renamed, [json!({"threadId":"first","name":"Two words"})]);
    play.reply("thread/name/set", json!({}));
    assert_eq!(play.words(), ["/rename Two words"]);
    play.says("/plan");
    play.fail("thread/settings/update", "Rejected");
    play.says("/goal");
    assert_eq!(
        play.command()["m"],
        "thread/goal/get",
        "the refused one stays behind"
    );
    play.opens("second");
    play.reply(
        "thread/goal/get",
        json!({"goal":{"objective":"old","status":"active"}}),
    );
    assert!(play.words().is_empty());
    assert_eq!(play.waiting(), [("/plan", true), ("/goal", true)]);

    play.writes("/rename as text", true);
    assert_eq!(play.command()["m"], "turn/start");
    assert_eq!(play.command()["p"]["input"][0]["text"], "/rename as text");
    play.note(
        "item/completed",
        json!({"turnId":"one","item":wrote("a", "/rename as text")}),
    );
    play.note(
        "turn/completed",
        json!({"turn":turn("one", "completed", &[])}),
    );
    play.says("/review --base main");
    assert_eq!(calls(&play, "review/start")[0]["target"]["branch"], "main");
    play.loses();
    play.greets("second");
    assert_eq!(calls(&play, "review/start").len(), 1);
    assert_eq!(play.waiting().last(), Some(&("/review --base main", true)));
}

fn models() -> Value {
    let model = |name: &str, usual: &str, others: &[&str]| {
        let levels = others.iter().map(|level| json!({"reasoningEffort":level}));
        json!({"model":name, "defaultReasoningEffort":usual,
            "supportedReasoningEfforts":levels.collect::<Vec<_>>()})
    };
    json!({"data":[
        model("small", "low", &["low", "high", "max"]),
        model("large", "medium", &["medium", "high"]),
    ]})
}

/// The server of Codex takes any name, and only the next message would fail.
#[test]
fn codex_gets_only_a_model_and_an_effort_of_its_list_and_then_the_next_message() {
    let mut play = Play::new("codex");
    let updates = |play: &Play| calls(play, "thread/settings/update");
    for unknown in ["/model nonsense", "/model --reasoning=nonsense"] {
        play.says(unknown);
        play.reply("model/list", models());
        assert_eq!(play.waiting().last(), Some(&(unknown, true)));
    }
    assert!(updates(&play).is_empty());

    play.says("/model large");
    play.reply("model/list", models());
    let large = |effort: &str| json!({"threadId":"first","model":"large","effort":effort});
    assert_eq!(updates(&play), [large("medium")], "as in its terminal");
    play.reply("thread/settings/update", json!({}));
    assert_eq!(play.words(), ["/model large", "large · medium"]);

    play.note(
        "thread/settings/updated",
        json!({"threadSettings":{"model":"small","effort":"max","serviceTier":"priority"}}),
    );
    let commands = play.agent.change("/model large");
    play.goes(commands);
    play.says("For the large one");
    assert!(
        calls(&play, "turn/start").is_empty(),
        "it waits for the model"
    );
    play.reply("model/list", models());
    assert_eq!(updates(&play)[1], large("high"), "the most that both have");
    assert_eq!(play.command()["m"], "turn/start");
    play.reply("thread/settings/update", json!({}));
    assert_eq!(play.agent.changed(), Some(agents::Change::Done));
    let runs = play.agent.runs(play.chat.facts());
    let runs = (runs.model.as_deref(), runs.effort.as_deref());
    assert_eq!(runs, (Some("large"), Some("high")), "also before the news");

    for (own, effort) in [("persistent", "persistent"), ("high", "medium")] {
        let mut play = Play::new("codex");
        let mut models = models();
        for (model, level) in [(0, "persistent"), (1, own)] {
            let levels = models["data"][model]["supportedReasoningEfforts"].as_array_mut();
            levels.unwrap().push(json!({"reasoningEffort":level}));
        }
        play.note(
            "thread/settings/updated",
            json!({"threadSettings":{"model":"small","effort":"persistent"}}),
        );
        let commands = play.agent.change("/model large");
        play.goes(commands);
        play.reply("model/list", models);
        assert_eq!(updates(&play), [large(effort)], "it is no measure");
    }
}

#[test]
fn a_goal_that_codex_works_on_stays_until_somebody_clears_it() {
    let mut play = Play::new("codex");
    let goal = |status: &str| json!({"goal":{"objective":"Old","status":status}});
    let goals = |on: bool| json!({"data":[{"name":"goals","enabled":on}]});
    for begins in ["/goal New", "/goal resume"] {
        play.says(begins);
        play.reply("experimentalFeature/list", goals(false));
        assert_eq!(play.waiting().last(), Some(&(begins, true)));
    }
    play.says("/goal New");
    play.reply("experimentalFeature/list", goals(true));
    play.reply("thread/goal/get", goal("paused"));
    assert_eq!(play.waiting().last(), Some(&("/goal New", true)));
    assert!(calls(&play, "thread/goal/set").is_empty());

    play.says("/goal clear");
    play.reply("thread/goal/clear", json!({"cleared":true}));
    play.says("/goal New");
    play.reply("experimentalFeature/list", goals(true));
    play.reply("thread/goal/get", json!({"goal":null}));
    assert_eq!(calls(&play, "thread/goal/set")[0]["objective"], "New");
    play.reply("thread/goal/set", goal("active"));

    play.says("/goal Next");
    play.reply("experimentalFeature/list", goals(true));
    play.reply("thread/goal/get", goal("complete"));
    assert_eq!(calls(&play, "thread/goal/set").len(), 1);
    play.reply("thread/goal/clear", json!({"cleared":true}));
    assert_eq!(calls(&play, "thread/goal/set")[1]["objective"], "Next");
}

#[test]
fn joining_codex_in_the_middle_shows_each_word_once_and_in_order() {
    let command =
        |id: &str| json!({"id":id,"type":"commandExecution","command":id,"status":"inProgress"});
    let live = |play: &mut Play| {
        play.note("turn/started", json!({"turn":{"id":"now"}}));
        play.note(
            "item/started",
            json!({"turnId":"now","item":command("two")}),
        );
        let delta = json!({"turnId":"now","itemId":"final","delta":"Both "});
        play.note("item/agentMessage/delta", delta);
    };
    for history_first in [false, true] {
        let mut play = joining();
        if !history_first {
            live(&mut play);
        }
        let items = [
            wrote("q", "Check them."),
            said("a", "Checking."),
            command("one"),
            command("two"),
        ];
        let mut now = turn("now", "inProgress", &items);
        if !history_first {
            now["items"]
                .as_array_mut()
                .unwrap()
                .push(said("final", "Both files."));
        }
        play.reply(
            "thread/turns/list",
            json!({"nextCursor":"more","data":[
                now, turn("before", "completed", &[said("b", "Previous.")])
            ]}),
        );
        if history_first {
            live(&mut play);
        }
        play.reply(
            "thread/turns/list",
            json!({"nextCursor":"more","data":[
                turn("before", "completed", &[said("b", "Previous.")]),
                turn("oldest", "completed", &[said("c", "Before that.")])
            ]}),
        );
        assert_eq!(play.view.state, ChatState::Working);
        let done = json!({"turn":turn("now", "completed", &[said("final", "Both files.")])});
        for _ in 0..2 {
            play.note("turn/completed", done.clone());
        }
        assert_eq!(
            play.words(),
            [
                "Before that.",
                ".",
                "Previous.",
                ".",
                "Check them.",
                "Checking.",
                "Both files.",
                "."
            ]
        );
        assert_eq!(play.tools().len(), 2);

        play.take(json!({"k":"note","m":"thread/started","p":{"thread":{"id":"other","ephemeral":false}}}));
        let stale = turn("stale", "completed", &[said("s", "Stale.")]);
        play.reply("thread/turns/list", json!({"data":[stale]}));
        assert!(play.words().is_empty(), "a page of the other conversation");
    }
}

#[test]
fn only_the_complete_plan_of_codex_is_offered_and_an_approval_starts_the_work() {
    let approval = ChatAnswer::Plan {
        choice: PlanChoice::Go,
    };
    let refusal = ChatAnswer::Deny {
        text: Some("Only check.".to_owned()),
    };
    for (answer, words, mode) in [
        (approval, "Implement the plan.", json!("default")),
        (refusal, "Only check.", Value::Null),
    ] {
        let plan = |id: &str, text: &str| json!({"id":id,"type":"plan","text":text});
        let mut play = joining();
        for (mode, effort) in [("default", "low"), ("plan", "medium")] {
            play.note(
                "thread/settings/updated",
                json!({"threadSettings":{
                    "model":"small", "effort":effort, "collaborationMode":{"mode":mode}
                }}),
            );
        }
        play.note(
            "item/plan/delta",
            json!({"turnId":"now","itemId":"p","delta":"Check "}),
        );
        play.reply(
            "thread/turns/list",
            json!({"data":[
                turn("now", "inProgress", &[]),
                turn("past", "completed", &[plan("old", "Superseded.")])
            ]}),
        );
        assert!(play.view.asks.is_empty());
        let whole = plan("p", "Check and test the files.");
        play.note(
            "turn/completed",
            json!({"turn":turn("now", "completed", &[whole])}),
        );
        assert!(
            matches!(&play.view.asks[0].body, AskBody::Plan { text, .. } if text == "Check and test the files.")
        );
        let commands = play.agent.change("/model --reasoning=high");
        play.goes(commands);
        play.reply("model/list", models());
        assert_eq!(calls(&play, "thread/settings/update")[0]["effort"], "high");
        assert!(!play.agent.leaves_question(&play.chat), "it is open");
        play.answer(&answer);
        assert!(
            play.agent.leaves_question(&play.chat),
            "the terminal still asks"
        );
        let start = &calls(&play, "turn/start")[0];
        assert_eq!(start["input"][0]["text"], words);
        assert_eq!(start["collaborationMode"]["mode"], mode);
        if !mode.is_null() {
            let settings = &start["collaborationMode"]["settings"];
            assert_eq!(settings["reasoning_effort"], "high");
        }
        play.note(
            "item/completed",
            json!({"turnId":"next","item":wrote("w", words)}),
        );
        assert_eq!(play.words().last(), Some(&words));
        assert_eq!(calls(&play, "turn/start").len(), 1);
    }
}

#[test]
fn a_plan_that_gets_its_answer_in_the_terminal_of_codex_gets_no_key_there() {
    let mut play = joining();
    play.reply("thread/turns/list", json!({"data":[]}));
    let plan = json!({"id":"p","type":"plan","text":"Check the files."});
    play.note(
        "turn/completed",
        json!({"turn":turn("now", "completed", &[plan])}),
    );
    assert_eq!(play.view.asks.len(), 1);
    play.note("turn/started", json!({"turn":{"id":"next"}}));
    assert!(play.view.asks.is_empty());
    assert!(!play.agent.leaves_question(&play.chat));
}

#[test]
fn a_stop_ends_the_worker_of_the_review_that_the_person_saw() {
    let interrupts = |play: &Play| calls(play, "turn/interrupt");
    let mut play = Play::new("codex");
    play.says("/review");
    let root = json!({"id":"root","rootTurnId":null,"status":"inProgress"});
    play.reply("review/start", json!({"turn":root}));
    play.stop();
    play.note("turn/started", json!({"turn":root}));
    assert!(interrupts(&play).is_empty(), "only its worker takes a stop");
    play.note(
        "turn/started",
        json!({"turn":{"id":"worker","rootTurnId":"root","status":"inProgress"}}),
    );
    assert_eq!(
        interrupts(&play),
        [json!({"threadId":"first","turnId":"worker"})]
    );
    play.fail("turn/interrupt", "Interrupt refused");
    assert_eq!(play.view.state, ChatState::Working);
    play.stop();
    assert_eq!(interrupts(&play).len(), 2, "the person can try again");
    play.note(
        "turn/completed",
        json!({"turn":turn("root", "interrupted", &[])}),
    );
    assert_eq!(play.words().last(), Some(&"stopped"));
    assert_eq!(play.view.state, ChatState::Idle);
}

#[test]
fn the_pictures_of_codex_are_copied_and_its_own_files_stay_as_they_are() {
    use base64::Engine as _;

    const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

    let folder = tempfile::tempdir().expect("a folder");
    let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
    let (shot, store) = (folder.join("shot.png"), folder.join("kept"));
    std::fs::write(&shot, PICTURE).expect("Codex's file");
    let changed = || {
        std::fs::metadata(&shot)
            .and_then(|file| file.modified())
            .ok()
    };
    let before = changed();
    let data = crate::pipe::BASE64.encode(PICTURE);

    let mut private = json!({"type":"mcpToolCall","arguments":{"type":"localImage","path":shot},
        "result":{"content":[],"_meta":{"type":"image","data":data}}});
    let original = private.clone();
    assert!(!agents::codex::has_pictures(&private));
    agents::codex::take_pictures(&mut private, &store);
    assert_eq!(private, original);
    assert!(
        !store.exists(),
        "what a tool keeps to itself is no picture of the chat"
    );

    let content = json!([
        {"type":"localImage","path":shot},
        {"type":"image","url":format!("data:image/png;base64,{data}")},
        {"type":"image","url":"https://example.com/elsewhere.png"},
        {"type":"imageGeneration","result":data},
    ]);
    let mut page = json!({"k":"reply","n":1,"r":{"data":[
        {"id":"turn 1","items":[{"type":"userMessage","content":content}]},
    ]}});
    assert!(agents::codex::has_pictures(&page));
    agents::codex::take_pictures(&mut page, &store);
    let content = &page["r"]["data"][0]["items"][0]["content"];
    let kept = pictures::of(&content[0]).expect("the picture of the file");
    assert_eq!((kept.width, kept.height), (1, 1));
    assert!(store.join(&kept.name).is_file());
    assert_eq!(pictures::of(&content[1]).as_ref(), Some(&kept));
    assert_eq!(
        pictures::of(&content[2]),
        None,
        "nothing comes from elsewhere"
    );
    assert_eq!(pictures::of(&content[3]).as_ref(), Some(&kept));
    assert_eq!(
        content[3].get("result"),
        None,
        "the bytes stay out of the chat"
    );
    assert_eq!(std::fs::read(&shot).expect("Codex's file"), PICTURE);
    assert_eq!(changed(), before);
}
