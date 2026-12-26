use super::*;
use crate::chat::{MOST_MESSAGE, questions::ChatAnswer};

/// The same form as Copilot and Antigravity ask it.
fn asked(schema: &Value) -> [Play; 2] {
    let form = json!({"message":"Choose a destination","requestedSchema":schema});
    let mut antigravity = Play::new("antigravity");
    antigravity.says("Begin");
    antigravity.take(json!({"k":"request","id":"question","m":"elicitation/create","p":form}));
    let mut copilot = Play::new("copilot");
    copilot.take(json!({"k":"ask","ask":"question","form":form}));
    [antigravity, copilot]
}

fn typed(words: &str) -> ChatAnswer {
    ChatAnswer::Deny {
        text: Some(words.to_owned()),
    }
}

/// For each question the places of the options, or words.
fn given(answers: Value) -> ChatAnswer {
    serde_json::from_value(json!({"kind":"answers","answers":answers})).unwrap()
}

#[test]
fn an_agent_hears_each_answer_under_its_own_name_and_only_what_its_form_allows() {
    let field = |shape: Value| json!({"properties":{"field":shape}});
    let trip = json!({"required":["city","seats"],"properties":{
        "city":{"title":"City","type":"string","oneOf":[{"title":"Zürich","const":"zrh"},{"title":"Basel","const":"bsl"}]},
        "routes":{"title":"Routes","type":"array","items":{"anyOf":[{"title":"Rail","const":"train"},{"title":"Air","const":"flight"}]}},
        "seats":{"title":"Seats","type":"integer","minimum":1}
    }});
    let cases: [(Value, ChatAnswer, Value); 14] = [
        (
            trip.clone(),
            given(json!([[0], [0, 1], ["2"]])),
            json!({"city":"zrh","routes":["train","flight"],"seats":2}),
        ),
        (
            trip.clone(),
            given(json!([[0], [], ["2"]])),
            json!({"city":"zrh","seats":2}),
        ),
        (trip.clone(), given(json!([[0], [0], ["0"]])), Value::Null),
        (
            trip.clone(),
            given(json!([["Elsewhere"], [0], ["2"]])),
            Value::Null,
        ),
        (trip.clone(), given(json!([[0], [2], ["2"]])), Value::Null),
        (trip.clone(), given(json!([[0], [0]])), Value::Null),
        (
            field(json!({"type":"string"})),
            typed(" Montréal 🚃 "),
            json!({"field":"Montréal 🚃"}),
        ),
        (
            field(json!({"type":"string","maxLength":1})),
            given(json!([["aa"]])),
            Value::Null,
        ),
        (
            field(json!({"type":"number","minimum":-1})),
            typed("3.5"),
            json!({"field":3.5}),
        ),
        (
            field(json!({"type":"number","minimum":-1})),
            typed("NaN"),
            Value::Null,
        ),
        (
            field(json!({"type":"array","items":{"enum":["a","b"]},"minItems":2})),
            given(json!([[0]])),
            Value::Null,
        ),
        (
            field(json!({"type":"boolean"})),
            given(json!([[1]])),
            json!({"field":false}),
        ),
        (
            field(json!({"type":"boolean"})),
            given(json!([[]])),
            json!({}),
        ),
        (
            field(json!({"type":"string"})),
            ChatAnswer::Deny { text: None },
            json!("decline"),
        ),
    ];
    for (schema, answer, content) in cases {
        for mut play in asked(&schema) {
            let hears = match &content {
                Value::Null => None,
                Value::String(_) => Some(json!({"action":"decline"})),
                content => Some(json!({"action":"accept","content":content})),
            };
            let name = play.agent.kind().name();
            assert_eq!(play.answer(&answer), hears, "{name} {schema} {answer:?}");
            assert_eq!(play.view.asks.is_empty(), hears.is_some(), "{name}");
        }
    }

    let other = json!({"properties":{"q1":{"type":"string","title":"City","enum":["Berlin","Paris"]},
        "q1_other":{"type":"string","title":"Other"}}});
    let [mut play, _] = asked(&other);
    let hears = play.answer(&typed("Bern"));
    assert_eq!(
        hears,
        Some(json!({"action":"accept","content":{"q1_other":"Bern"}}))
    );
}

#[test]
fn words_that_answer_no_field_are_the_next_message_or_leave_the_question_open() {
    let schema = json!({"properties":{
        "city":{"title":"Destination","type":"string"},
        "route":{"title":"Route","type":"string","enum":["Rail","Air"]}
    }});
    for mut play in asked(&schema) {
        for n in 0..MOST_QUEUED {
            play.says(&format!("earlier {n}"));
        }
        let too_long = typed(&"x".repeat(MOST_MESSAGE + 1));
        assert_eq!(play.answer(&too_long), None);
        assert_eq!(play.view.asks.len(), 1);
        let words = typed(" /plan something else ");
        assert_eq!(play.answer(&words), Some(json!({"action":"decline"})));
        assert!(play.view.asks.is_empty());
        assert_eq!(play.view.queued.len(), MOST_QUEUED + 1);
        let wrote = &play.view.queued[0];
        assert_eq!(
            (&*wrote.text, &wrote.by),
            ("/plan something else", &Some(sam()))
        );
    }
}

#[test]
fn a_form_that_the_chat_cannot_show_whole_is_left_to_the_agent() {
    let many = (0..=MOST_OPTIONS)
        .map(|n| n.to_string())
        .collect::<Vec<_>>();
    for schema in [
        json!({}),
        json!({"required":["unknown"],"properties":{"city":{"type":"string"}}}),
        json!({"properties":{"nested":{"type":"object","title":"Not a field"}}}),
        json!({"properties":{"route":{"type":"string","oneOf":[{"title":"Same","const":"one"},{"title":"Same","const":"two"}]}}}),
        json!({"properties":{"route":{"type":"string","enum":many}}}),
    ] {
        for play in asked(&schema) {
            assert!(
                play.view.asks.is_empty(),
                "{} {schema}",
                play.agent.kind().name()
            );
        }
    }
}

#[test]
fn a_yes_shows_in_the_language_of_the_reader_and_is_chosen_by_its_place() {
    let schema = json!({"properties":{"sure":{"type":"boolean"}}});
    for mut play in asked(&schema) {
        let mut shown = serde_json::to_value(&play.view.asks[0].body).unwrap();
        crate::text::render(&mut shown, crate::text::Language::German);
        let options = &shown["questions"][0]["options"];
        assert_eq!(*options, json!([{"label":"Ja"}, {"label":"Nein"}]));
        let hears = play.answer(&given(json!([[0]])));
        assert_eq!(
            hears,
            Some(json!({"action":"accept","content":{"sure":true}}))
        );
    }
}
