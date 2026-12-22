use super::*;

fn with_form(schema: &Value) -> [Play; 2] {
    let (before, _) = split_at(antigravity!("allow"), "\"k\":\"request\"");
    let mut antigravity = Play::antigravity(&before, &[]);
    let mut copilot = Play::copilot("", &[]);
    let form = json!({"message":"Choose a destination", "requestedSchema":schema});
    antigravity.take(&json!({"k":"request", "id":"question", "m":"elicitation/create", "p":form}));
    copilot.take(&json!({"k":"ask","ask":"squestion","form":form}));
    [antigravity, copilot]
}

#[test]
fn provider_forms_can_omit_an_optional_comment_but_not_the_required_city() {
    let schema = json!({"required":["city"],"properties":{
        "city":{"type":"string","title":"City"},
        "comment":{"type":"string","title":"Comment"}
    }});
    for mut play in with_form(&schema) {
        let AskBody::Question { questions } = &play.view.asks[0].body else {
            panic!("a question")
        };
        assert!(!questions[0].optional && questions[1].optional);
        let answer = |a: &str, b: &str| ChatAnswer::Answers {
            answers: vec![vec![a.to_owned()], vec![b.to_owned()]],
        };
        assert_eq!(
            play.agent
                .decision(&mut play.chat, "squestion", &answer("Paris", ""), None),
            Some(json!({"action":"accept","content":{"city":"Paris"}}))
        );
        assert!(
            play.agent
                .decision(&mut play.chat, "squestion", &answer("", "note"), None)
                .is_none()
        );
        let typed = ChatAnswer::Deny {
            text: Some("Actually skip this".into()),
        };
        assert_eq!(
            play.agent
                .decision(&mut play.chat, "squestion", &typed, None),
            Some(json!({"action":"decline"}))
        );
        assert_eq!(play.chat.queued().len(), 1);
    }
    for mut play in with_form(&json!({"properties":{"rail":{"type":"boolean"}}})) {
        let empty = ChatAnswer::Answers {
            answers: vec![vec![]],
        };
        assert_eq!(
            play.agent
                .decision(&mut play.chat, "squestion", &empty, None),
            Some(json!({"action":"accept","content":{}}))
        );
    }
}

#[test]
fn provider_forms_keep_typed_text_and_numbers_and_distinguish_declines() {
    for (kind, typed, value) in [
        ("string", " Montréal 🚃 ", json!("Montréal 🚃")),
        ("integer", "42", json!(42)),
        ("number", "3.5", json!(3.5)),
    ] {
        let schema = json!({"properties":{"field":{"type":kind,"title":"Answer"}}});
        for mut play in with_form(&schema) {
            assert_eq!(play.view.asks.len(), 1);
            let answer = |text: Option<&str>| ChatAnswer::Deny {
                text: text.map(str::to_owned),
            };
            let ask = "squestion";
            assert_eq!(
                play.agent
                    .decision(&mut play.chat, ask, &answer(None), None),
                Some(json!({"action":"decline"}))
            );
            if kind != "string" {
                assert_eq!(
                    play.agent
                        .decision(&mut play.chat, ask, &answer(Some("NaN")), None),
                    None
                );
            }
            let given = play
                .agent
                .decision(&mut play.chat, ask, &answer(Some(typed)), None)
                .unwrap();
            assert_eq!(
                given,
                json!({"action":"accept","content":{"field":value}}),
                "{}",
                play.agent.name()
            );
            play.agent.answered(&mut play.chat, ask, &given);
            play.follow();
            assert!(play.view.asks.is_empty());
        }
    }
}

#[test]
fn provider_forms_keep_labels_distinct_from_the_values_the_agent_requested() {
    let schema = json!({"properties":{
        "city":{"title":"City","type":"string","oneOf":[{"title":"Zürich","const":"zrh"},{"title":"Basel","const":"bsl"}]},
        "routes":{"title":"Routes","type":"array","items":{"anyOf":[{"title":"Rail","const":"train"},{"title":"Air","const":"flight"}]}}
    }});
    for mut play in with_form(&schema) {
        let choose = |answers| ChatAnswer::Answers { answers };
        let mut answers = vec![vec!["Zürich".to_owned()]];
        assert!(
            play.agent
                .decision(&mut play.chat, "squestion", &choose(answers.clone()), None)
                .is_none()
        );
        answers.push(vec!["Rail".to_owned(), "Air".to_owned()]);
        let decision = play
            .agent
            .decision(&mut play.chat, "squestion", &choose(answers.clone()), None)
            .unwrap();
        assert_eq!(
            decision,
            json!({"action":"accept","content":{"city":"zrh","routes":["train","flight"]}})
        );
        answers[0] = vec!["unavailable".to_owned()];
        assert!(
            play.agent
                .decision(&mut play.chat, "squestion", &choose(answers), None)
                .is_none()
        );
    }
}

#[test]
fn provider_forms_respect_input_bounds_and_boolean_values() {
    for (shape, invalid, valid, value) in [
        (
            json!({"type":"string","maxLength":1}),
            vec!["aa"],
            vec!["🚃"],
            json!("🚃"),
        ),
        (
            json!({"type":"integer","maximum":5}),
            vec!["6"],
            vec!["5"],
            json!(5),
        ),
        (
            json!({"type":"number","minimum":-1}),
            vec!["-1.1"],
            vec!["-1.0"],
            json!(-1.0),
        ),
        (
            json!({"type":"array","items":{"enum":["a","b"]},"minItems":2}),
            vec!["a"],
            vec!["a", "b"],
            json!(["a", "b"]),
        ),
    ] {
        for mut play in with_form(&json!({"properties":{"field":shape}})) {
            let answer = |words: &[&str]| ChatAnswer::Answers {
                answers: vec![words.iter().map(|word| (*word).to_owned()).collect()],
            };
            assert_eq!(
                play.agent
                    .decision(&mut play.chat, "squestion", &answer(&invalid), None),
                None
            );
            let reply = play
                .agent
                .decision(&mut play.chat, "squestion", &answer(&valid), None)
                .unwrap();
            assert_eq!(reply["content"]["field"], value);
        }
    }
    for mut play in with_form(&json!({"properties":{"field":{"type":"boolean"}}})) {
        let AskBody::Question { questions } = &play.view.asks[0].body else {
            panic!("a question")
        };
        for (choice, value) in questions[0].options.iter().zip([true, false]) {
            let answer = ChatAnswer::Answers {
                answers: vec![vec![choice.label.clone()]],
            };
            assert_eq!(
                play.agent
                    .decision(&mut play.chat, "squestion", &answer, None)
                    .unwrap()["content"]["field"],
                value
            );
        }
    }
}

#[test]
fn provider_forms_require_all_fields_and_send_each_under_its_own_key() {
    let schema = json!({"required":["city","route","travellers"],"properties":{
        "city":{"title":"Destination","type":"string"},
        "route":{"title":"Route","type":"string","enum":["Rail","Air"]},
        "travellers":{"title":"Travellers","type":"integer","minimum":1}
    }});
    for mut play in with_form(&schema) {
        let AskBody::Question { questions } = &play.view.asks[0].body else {
            panic!("a question")
        };
        assert_eq!(
            questions
                .iter()
                .map(|q| q.question.as_str())
                .collect::<Vec<_>>(),
            ["Destination", "Route", "Travellers"]
        );
        assert!(questions[0].options.is_empty() && questions[2].options.is_empty());
        let answer = |count: &str| ChatAnswer::Answers {
            answers: vec![
                vec!["Zürich 🚃".into()],
                vec!["Rail".into()],
                vec![count.into()],
            ],
        };
        for invalid in [answer(" "), answer("0")] {
            assert!(
                play.agent
                    .decision(&mut play.chat, "squestion", &invalid, None)
                    .is_none()
            );
        }
        let given = play
            .agent
            .decision(&mut play.chat, "squestion", &answer("2"), None)
            .unwrap();
        assert_eq!(
            given,
            json!({"action":"accept","content":{"city":"Zürich 🚃","route":"Rail","travellers":2}})
        );
        play.agent.answered(&mut play.chat, "squestion", &given);
        play.follow();
        assert!(play.view.asks.is_empty());
    }
}

#[test]
fn form_instructions_stay_in_order_and_leave_the_card_open_if_there_is_no_room() {
    let schema = json!({"properties":{
        "city":{"title":"Destination","type":"string"},
        "route":{"title":"Route","type":"string","enum":["Rail","Air"]}
    }});
    let typed = ChatAnswer::Deny {
        text: Some(" /plan something else ".into()),
    };
    for mut play in with_form(&schema) {
        let ask = "squestion";
        for index in 0..MOST_QUEUED {
            play.chat
                .queue(format!("earlier {index}"), None, Vec::new())
                .unwrap();
        }
        assert!(
            play.agent
                .decision(&mut play.chat, ask, &typed, Some(&sam()))
                .is_none()
        );
        play.follow();
        assert_eq!(play.view.asks.len(), 1);
        play.chat.unqueue(&play.view.queued[0].id);
        let value = play
            .agent
            .decision(&mut play.chat, ask, &typed, Some(&sam()))
            .unwrap();
        assert_eq!(value, json!({"action":"decline"}));
        play.agent.answered(&mut play.chat, ask, &value);
        play.follow();
        assert!(play.view.asks.is_empty());
        assert_eq!(play.view.queued.len(), MOST_QUEUED);
        let last = play.view.queued.last().unwrap();
        assert_eq!(last.said, "/plan something else");
        assert!(last.literal);
        assert_eq!(last.by, Some(sam()));
    }
}

#[test]
fn provider_forms_never_ask_a_blank_question_or_offer_a_partial_form() {
    for schema in [
        json!({}),
        json!({"required":["unknown"],"properties":{"city":{"type":"string"}}}),
        json!({"required":"city","properties":{"city":{"type":"string"}}}),
        json!({"properties":{"nested":{"type":"object","title":"Not a field"}}}),
        json!({"properties":{"route":{"type":"string","oneOf":[{"title":"Same","const":"one"},{"title":"Same","const":"two"}]}}}),
        json!({"properties":{"route":{"type":"string","enum":(0..=MOST_OPTIONS).map(|n| n.to_string()).collect::<Vec<_>>()}}}),
    ] {
        for play in with_form(&schema) {
            assert!(play.view.asks.is_empty(), "{}", play.agent.name());
            assert!(
                !play
                    .tools()
                    .iter()
                    .any(|tool| tool.state == ToolState::Asking)
            );
        }
    }
}

#[test]
fn antigravity_routes_a_typed_alternative_only_to_the_associated_other_field() {
    let schema = json!({"properties":{"q1":{"type":"string","title":"Destination","enum":["Berlin","Paris"]},
        "q1_other":{"type":"string","title":"Other"}}});
    let [mut play, _] = with_form(&schema);
    let typed = ChatAnswer::Deny {
        text: Some("Bern".to_owned()),
    };
    let value = play
        .agent
        .decision(&mut play.chat, "squestion", &typed, None)
        .unwrap();
    assert_eq!(
        value,
        json!({"action":"accept","content":{"q1_other":"Bern"}})
    );
    play.agent.answered(&mut play.chat, "squestion", &value);
    play.follow();
    assert!(matches!(&play.tools().last().unwrap().detail,
        Some(ToolDetail::Question { answers, .. }) if answers==&["Bern"]));
}
