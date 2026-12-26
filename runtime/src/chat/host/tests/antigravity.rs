use super::*;
use crate::chat::{
    FromNote,
    facts::ChatState,
    items::{ChatBody, ChatNote},
    questions::ChatAnswer,
    steps::{ToolDetail, ToolKind, ToolState},
};

fn update(session: &str, update: Value) -> Value {
    json!({"k":"note","m":"session/update","p":{"sessionId":session,"update":update}})
}

/// The turn of the record until Antigravity asks for its first permission, and that question.
fn asking() -> (Play, Value) {
    let (before, request) = until(record!("antigravity/allow"), "request");
    (Play::of("antigravity", &before, &[]), request)
}

#[test]
fn antigravity_hears_the_answers_of_a_person_and_its_history_comes_back() {
    let allowed = [ChatAnswer::Allow, ChatAnswer::Allow];
    let play = Play::of("antigravity", record!("antigravity/allow"), &allowed);
    let words = "I listed the files and wrote notes.txt.";
    assert_eq!(
        play.words(),
        ["List the files, then write notes.txt.", words, "."]
    );
    let [command, write] = play.tools()[..] else {
        panic!("two calls");
    };
    assert_eq!(
        (command.state, write.state),
        (ToolState::Done, ToolState::Done)
    );
    assert!(
        matches!(&command.detail, Some(ToolDetail::Command { output, .. }) if output == "a.txt")
    );
    assert_eq!((write.kind, &*write.target), (ToolKind::Write, "notes.txt"));

    let play = Play::of("antigravity", record!("antigravity/load"), &[]);
    let request = "Change a.txt to two, then read missing.txt.";
    assert_eq!(play.words(), [request, "a.txt now says two."]);
    let states = play
        .tools()
        .iter()
        .map(|tool| tool.state)
        .collect::<Vec<_>>();
    assert_eq!(
        states,
        [ToolState::Done, ToolState::Done, ToolState::Failed]
    );
}

/// It brings the words of a message first, and each picture after them.
#[test]
fn a_question_from_a_note_comes_back_whole_when_antigravity_loads_its_history() {
    let note = FromNote {
        name: "Whales".to_owned(),
        text: "They sing.".to_owned(),
    };
    let asked = note.asked("Why?", false);
    let mut play = Play::new("antigravity");
    for content in [
        json!({"type":"text","text":asked}),
        json!({"type":"image","mimeType":"image/png","data":""}),
    ] {
        let piece = json!({"sessionUpdate":"user_message_chunk","content":content});
        play.take(update("first", piece));
    }
    let [item] = &play.view.items[..] else {
        panic!("one message");
    };
    let ChatBody::Person {
        text,
        from_note,
        pictures,
        ..
    } = &item.body
    else {
        panic!("a person wrote it");
    };
    assert_eq!(
        (&**text, from_note, pictures.len()),
        ("Why?", &Some(note), 1)
    );
}

#[test]
fn an_unavailable_one_time_rejection_never_becomes_a_permanent_rejection() {
    let (mut play, mut request) = asking();
    request["p"]["options"][1]["kind"] = json!("reject_always");
    play.take(request);
    assert_eq!(play.answer(&ChatAnswer::Always), None);
    let hears = play.answer(&ChatAnswer::Deny { text: None });
    assert_eq!(hears, Some(json!({"outcome":{"outcome":"cancelled"}})));
}

#[test]
fn antigravity_asks_only_for_the_running_turn_of_its_conversation() {
    let (mut play, request) = asking();
    let mut other = request.clone();
    other["p"]["sessionId"] = json!("another");
    play.take(other);
    assert!(play.view.asks.is_empty());
    play.take(request.clone());
    play.take(json!({"k":"request","id":1,"m":"elicitation/create","p":{
        "requestedSchema":{"properties":{"answer":{"type":"string","title":"Which one?"}}}
    }}));
    assert_eq!(play.view.asks.len(), 2);
    play.stop();
    assert_eq!(
        play.sent
            .iter()
            .filter(|call| call["m"] == "session/cancel")
            .count(),
        1
    );
    play.take(request.clone());
    assert!(play.view.asks.is_empty());
    play.reply("session/prompt", json!({"stopReason":"cancelled"}));
    play.take(request);
    assert!(play.view.asks.is_empty());
    assert_eq!(play.words().last(), Some(&"stopped"));
}

#[test]
fn a_message_goes_into_the_running_turn_of_antigravity_or_starts_the_next_one() {
    let session = "first";
    let words = |text: &str| json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}});
    for taken in [true, false] {
        let mut play = Play::new("antigravity");
        play.says("Begin");
        play.says("Also this");
        play.take(update("other", words("Elsewhere")));
        assert_eq!(play.waiting(), [("Also this", false)]);
        if taken {
            play.take(update(session, words("Both.")));
            assert_eq!(play.words(), ["Begin", "Also this", "Both."]);
            assert!(play.waiting().is_empty());
        } else {
            play.reply("session/prompt", json!({"stopReason":"end_turn"}));
            play.fail("session/prompt", "Too late");
            assert_eq!(
                play.words(),
                ["Begin", "failed", "Also this"],
                "it starts the next turn"
            );
            assert_eq!(
                play.sent.last().unwrap()["p"]["prompt"][0]["text"],
                "Also this"
            );
        }
    }
}

#[test]
fn an_antigravity_restore_never_substitutes_a_new_conversation() {
    let hello = |loads: bool| {
        json!({"k":"hello","agent":"antigravity","start":{"resume":"first"},
            "started":{"agentCapabilities":{"loadSession":loads}}})
    };
    let mut unsupported = Play::alone("antigravity");
    unsupported.take(hello(false));
    let mut rejected = Play::alone("antigravity");
    rejected.take(hello(true));
    rejected.fail("session/load", "The conversation could not be loaded.");
    let mut exchanged = Play::alone("antigravity");
    exchanged.take(hello(true));
    exchanged.reply("session/load", json!({"sessionId":"different"}));
    for mut play in [unsupported, rejected, exchanged] {
        play.says("Waiting");
        assert_eq!(play.waiting(), [("Waiting", false)]);
        assert!(play.sent.iter().all(|call| call["m"] == "session/load"));
        assert_eq!(
            (play.agent.conversation(), play.view.state),
            (None, ChatState::Away)
        );
        assert!(matches!(
            play.view.items[0].body,
            ChatBody::Note {
                note: ChatNote::Failed { .. }
            }
        ));
    }
}
