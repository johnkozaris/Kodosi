use super::*;

const TURN: &str = "turn-1";

/// What the floor decided since this was asked last.
fn did(floor: &mut Floor) -> Vec<Action> {
    std::mem::take(&mut floor.out)
}

fn says(actions: &[Action]) -> Vec<(u64, String)> {
    actions
        .iter()
        .filter_map(|action| match action {
            Action::Say { sentence, text, .. } => Some((*sentence, text.clone())),
            _ => None,
        })
        .collect()
}

fn sent(actions: &[Action]) -> Option<(String, Option<Heard>)> {
    actions.iter().find_map(|action| match action {
        Action::Send { text, heard, .. } => Some((text.clone(), heard.clone())),
        _ => None,
    })
}

fn cut(turn: &str) -> Action {
    Action::Cut {
        turn: turn.to_owned(),
    }
}

fn after(now: Instant, milliseconds: u64) -> Instant {
    now + Duration::from_millis(milliseconds)
}

fn asked(floor: &mut Floor, now: Instant) {
    floor.words("What needs me", "", now);
    floor.utterance_end(now);
    assert!(sent(&did(floor)).is_some());
    floor.sent(TURN);
}

fn speaking(floor: &mut Floor, now: Instant) -> u64 {
    asked(floor, now);
    floor.answer_text(TURN, "m1", "Two sessions need you. The first", None, now);
    let first = says(&did(floor))[0].0;
    assert!(floor.sound_started(first));
    first
}

#[test]
fn a_spoken_question_gets_a_spoken_answer_and_the_person_speaks_next_when_it_played() {
    let mut floor = Floor::default();
    let now = Instant::now();
    floor.words("", "What needs", now);
    assert_eq!(floor.shown().words, "What needs");
    floor.words("What needs me", "", now);
    floor.utterance_end(now);
    let question = ("What needs me".to_owned(), None);
    assert_eq!(sent(&did(&mut floor)), Some(question));
    assert_eq!(floor.shown().phase, TalkPhase::Thinking);

    floor.answer_text(TURN, "m1", "Two sessions need you. The", None, now);
    let first = says(&did(&mut floor));
    assert_eq!(first, [(1, "Two sessions need you.".to_owned())]);
    floor.sound_started(1);
    assert_eq!(floor.shown().phase, TalkPhase::Speaking);
    assert_eq!(floor.shown().saying, "Two sessions need you.");
    floor.answer_text(TURN, "m1", " first is api.", None, now);
    assert_eq!(did(&mut floor), []);
    floor.answer_ended(TURN, now);
    let second = says(&did(&mut floor));
    assert_eq!(second, [(2, "The first is A P I.".to_owned())]);
    floor.played(1, now);
    floor.sound_started(2);
    assert_eq!(floor.shown().saying, "The first is api.");
    floor.played(2, now);
    assert_eq!(floor.shown().phase, TalkPhase::Listening);
    assert_eq!(floor.due(), None);
}

#[test]
fn words_over_dosis_voice_stop_it_cut_the_turn_and_tell_what_the_person_heard() {
    let mut floor = Floor::default();
    let now = Instant::now();
    let first = speaking(&mut floor, now);
    floor.voice(true, now);
    assert!(floor.shown().low);
    floor.words("", "wait what about", now);
    let stopped = did(&mut floor);
    assert_eq!(stopped, [Action::Hush, cut(TURN), Action::Silent]);
    assert_eq!(floor.shown().phase, TalkPhase::Listening);
    floor.played(first, now);
    floor.answer_text(TURN, "m1", " is api.", None, now);
    floor.answer_ended(TURN, now);
    assert_eq!(did(&mut floor), []);
    floor.words("wait what about the tests", "", now);
    floor.utterance_end(now);
    let heard = Heard {
        heard: String::new(),
        cut_off: Some("Two sessions need you.".to_owned()),
    };
    assert_eq!(
        sent(&did(&mut floor)),
        Some(("wait what about the tests".to_owned(), Some(heard)))
    );
}

#[test]
fn a_late_unspaced_phrase_still_interrupts_the_current_answer() {
    for words in ["我想问别的", "違う話をしよう"] {
        let mut floor = Floor::new(true);
        let now = Instant::now();
        speaking(&mut floor, now);
        floor.voice(true, now);
        floor.voice(false, after(now, 200));
        let later = after(now, 1900);
        floor.words("", words, later);
        floor.utterance_end(later);
        let actions = did(&mut floor);
        assert_eq!(actions[0], Action::Hush);
        assert_eq!(sent(&actions).unwrap().0, words);
    }
}

#[test]
fn a_cloud_stop_interrupts_audio_once_and_never_submits_the_command_as_a_message() {
    for (draft, confirmed) in [("Σταμάτα", "Σταμάτα."), ("停", "停。")] {
        let mut floor = Floor::new(true);
        let now = Instant::now();
        speaking(&mut floor, now);
        floor.voice(true, now);
        floor.words("", draft, now);
        assert!(did(&mut floor).contains(&Action::Hush));
        floor.words("", confirmed, now);
        floor.utterance_end(now);
        assert_eq!(did(&mut floor), []);
        assert_eq!(floor.shown().phase, TalkPhase::Listening);
    }
}

#[test]
fn dosis_voice_that_the_device_sends_back_over_a_whole_answer_is_not_the_persons_words() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    let text = "Two of your sessions need you. The first of them is api.";
    floor.answer_text(TURN, "m1", text, None, now);
    floor.answer_ended(TURN, now);
    let sentences = says(&did(&mut floor));
    floor.sound_started(sentences[0].0);
    floor.voice(true, now);
    floor.words("", "Two of your sessions feed you", after(now, 800));
    assert_eq!(floor.shown().words, "");
    floor.played(sentences[0].0, after(now, 1_500));
    floor.sound_started(sentences[1].0);
    let echo = "Two of your sessions feed you. The first of";
    floor.words("", echo, after(now, 2_200));
    assert_eq!(did(&mut floor), [], "Dosi goes on");

    let heard = format!("{echo} Wait, which one");
    floor.words("", &heard, after(now, 2_800));
    assert!(did(&mut floor).contains(&Action::Hush));
    floor.words(&heard, "", after(now, 3_000));
    floor.utterance_end(after(now, 3_700));
    assert_eq!(sent(&did(&mut floor)).unwrap().0, "Wait, which one");
}

#[test]
fn words_before_the_answer_sounds_go_on_from_the_words_before_and_get_one_answer() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.words("", "and the web", after(now, 400));
    let answer = "Two sessions need you. The first";
    floor.answer_text(TURN, "m1", answer, None, after(now, 500));
    assert_eq!(did(&mut floor), [], "Dosi does not speak over the person");
    floor.words("and the web session too", "", after(now, 900));
    floor.utterance_end(after(now, 1_600));
    assert_eq!(
        did(&mut floor),
        [
            cut(TURN),
            Action::Send {
                text: "and the web session too".to_owned(),
                heard: None,
                continues: true,
                told: Vec::new(),
            },
        ]
    );
    floor.answer_text(TURN, "m1", " is api. The second", None, after(now, 1_700));
    floor.answer_stopped(TURN, now);
    assert_eq!(did(&mut floor), [], "an answer to a part is not said");

    floor.sent("turn-2");
    let answer = "Three sessions need you. The first";
    floor.answer_text("turn-2", "m2", answer, None, after(now, 2_500));
    assert_eq!(says(&did(&mut floor)).len(), 1);
}

#[test]
fn resumed_voice_holds_an_unplayed_answer_until_words_or_noise_are_resolved() {
    for continued in [true, false] {
        let mut floor = Floor::default();
        let now = Instant::now();
        asked(&mut floor, now);
        floor.answer_text(TURN, "reply", "First. Second. Third", None, after(now, 90));
        let held = says(&did(&mut floor));
        assert_eq!(held.len(), 2);
        floor.voice(true, after(now, 180));
        assert_eq!(did(&mut floor), [Action::Hush]);
        for (id, _) in &held {
            assert!(!floor.sound_started(*id));
            floor.played(*id, after(now, 220));
        }
        floor.tick(true, after(now, 1200));
        floor.voice(false, after(now, 1300));
        assert!(says(&did(&mut floor)).is_empty());
        if continued {
            floor.words("and the tests too", "", after(now, 2100));
            floor.utterance_end(after(now, 3500));
            let actions = did(&mut floor);
            assert_eq!(actions[0], cut(TURN));
            assert!(sent(&actions).is_some());
        } else {
            floor.tick(true, after(now, 3000));
            let again = says(&did(&mut floor));
            for ((next, text), (old, original)) in again.iter().zip(&held) {
                assert_ne!(next, old);
                assert_eq!(text, original);
            }
            assert_eq!(again.len(), held.len());
        }
    }
}

#[test]
fn a_question_takes_the_persons_next_words_as_its_answer() {
    let mut floor = Floor::default();
    let now = Instant::now();
    asked(&mut floor, now);
    floor.answer_question(TURN, "Which session? api, or web?");
    let question = says(&did(&mut floor));
    assert_eq!(question, [(1, "Which session? A P I, or web?".to_owned())]);
    floor.sound_started(1);
    floor.voice(true, now);
    floor.words("yes", "", now);
    floor.voice(false, now);
    floor.utterance_end(now + SOUND_AFTER);
    let actions = did(&mut floor);
    assert_eq!(actions[0], Action::Hush);
    assert!(!actions.contains(&cut(TURN)));
    assert_eq!(sent(&actions), Some(("yes".to_owned(), None)));
    floor.answer_text(TURN, "m2", "I told api. It", None, now);
    let more = says(&did(&mut floor));
    assert_eq!(more, [(2, "I told A P I.".to_owned())], "the turn goes on");
}

#[test]
fn a_turn_that_stops_or_says_nothing_lets_the_person_speak() {
    let mut floor = Floor::default();
    let now = Instant::now();
    speaking(&mut floor, now);
    floor.answer_stopped(TURN, now);
    assert_eq!(did(&mut floor), [Action::Hush, Action::Silent]);
    assert_eq!(floor.shown().phase, TalkPhase::Listening);

    asked(&mut floor, now);
    floor.answer_ended("a turn of another device", now);
    assert_eq!(floor.shown().phase, TalkPhase::Thinking);
    floor.answer_ended(TURN, now);
    assert_eq!(floor.shown().phase, TalkPhase::Listening);
    assert_eq!(floor.due(), None);
}

#[test]
fn the_caller_hears_a_failed_send_instead_of_a_success_cue() {
    for delay in [100, 700] {
        let mut floor = Floor::default();
        let now = Instant::now();
        floor.voice(true, now);
        floor.words("What needs me", "", now);
        floor.voice(false, now);
        floor.utterance_end(after(now, delay));
        floor.unsent("Cannot send", after(now, delay));
        floor.tick(false, after(now, 1000));
        let actions = did(&mut floor);
        assert!(!actions.contains(&Action::Cue(Cue::Heard)));
        assert!(actions.contains(&Action::Fill {
            text: "Cannot send".to_owned()
        }));
        assert_eq!(floor.shown().phase, TalkPhase::Listening);
    }
}
