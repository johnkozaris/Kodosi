use super::*;

fn start() -> (Talk, tempfile::TempDir) {
    let models = tempfile::tempdir().unwrap();
    let (messages, _) = mpsc::unbounded_channel();
    let talk = Talk::start(models.path(), std::sync::Arc::new(|_, _| {}), &messages);
    (talk, models)
}

fn voice(speaks: bool) -> Message {
    Message::Heard(ears::Heard::Voice(speaks))
}

fn finished() -> Message {
    Message::Heard(ears::Heard::Finished(true))
}

/// What goes to Dosi since this was asked last.
fn sent(talk: &mut Talk) -> Vec<(String, bool)> {
    std::iter::from_fn(|| talk.next())
        .filter_map(|step| match step {
            Do::Send {
                text, continues, ..
            } => Some((text, continues)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_settled_fragment_and_its_continuation_reach_dosi_as_one_request() {
    for gap in [1, 2] {
        let (mut talk, _models) = start();
        let now = Instant::now();
        let at = |ms| now + Duration::from_millis(ms);
        let first = Words {
            done: "Please check the weather.",
            pending: "",
            from: 0.,
            to: 1.,
        };
        talk.message(voice(true), now);
        talk.message(voice(false), at(1224));
        talk.words(first, true, at(1250));
        talk.message(finished(), at(1750));
        let resumed = 1000 + gap * 1000 + 128;
        talk.tick(|_| true, at(resumed));
        talk.message(voice(true), at(resumed));
        talk.tick(|_| true, at(resumed + 1300));
        talk.message(voice(false), at(resumed + 1400));
        let rest = Words {
            done: "In London tomorrow.",
            pending: "",
            from: 1.2,
            to: 4.,
        };
        talk.words(rest, true, at(resumed + 1500));
        talk.message(finished(), at(resumed + 1900));
        assert_eq!(sent(&mut talk), []);
        talk.tick(|_| true, at(resumed + 3700));
        let whole = "Please check the weather. In London tomorrow.";
        assert_eq!(sent(&mut talk), [(whole.to_owned(), false)]);
    }
}

#[test]
fn a_late_recognizer_result_cannot_finish_the_next_question() {
    let (mut talk, _models) = start();
    let now = Instant::now();
    let first = Words {
        done: "What needs me?",
        pending: "",
        from: 0.0,
        to: 1.0,
    };
    talk.message(voice(true), now);
    talk.message(voice(false), now);
    talk.words(first, false, now);
    let no_more = Words {
        done: "",
        to: 0.0,
        ..first
    };
    talk.words(no_more, true, now);
    assert_eq!(sent(&mut talk), []);
    talk.message(finished(), now);
    assert_eq!(sent(&mut talk), [(first.done.to_owned(), false)]);

    let second = Words {
        done: "",
        pending: "Can you open the notes?",
        from: 1.1,
        to: 2.0,
    };
    talk.message(voice(true), now);
    talk.words(second, false, now);
    talk.message(voice(false), now);
    talk.message(finished(), now);
    talk.words(first, true, now);
    talk.words(Words { done: "", ..first }, true, now);
    assert_eq!(sent(&mut talk), []);
    let corrected = Words {
        done: "Can you open the project notes?",
        pending: "",
        ..second
    };
    talk.words(corrected, true, now);
    assert_eq!(sent(&mut talk).len(), 1);
}
