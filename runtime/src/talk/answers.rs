//! What a talk hears of Dosi's items: only those of turns that began during the talk, each word once.

use std::collections::{BTreeSet, HashMap};

use tokio::time::Instant;
use uuid::Uuid;

use super::{fillers, floor::Floor};
use crate::dosi::{DosiBody, DosiItem, DosiTone, DosiToolStatus};

const OPTIONS_SAID: usize = 6;
const FAILED: &str = "That did not work. The chat says why.";

/// The question that waits for an answer.
#[derive(Debug)]
struct Asked {
    item: String,
    turn: String,
    options: Vec<String>,
}

#[derive(Debug, Default)]
struct Fed {
    bytes: usize,
    whole: bool,
}

#[derive(Debug)]
pub(super) struct Answers {
    since: String,
    texts: HashMap<String, Fed>,
    told: BTreeSet<String>,
    turns: BTreeSet<String>,
    ended: BTreeSet<String>,
    asked: Option<Asked>,
}

impl Default for Answers {
    fn default() -> Self {
        Self {
            since: Uuid::now_v7().to_string(),
            texts: HashMap::new(),
            told: BTreeSet::new(),
            turns: BTreeSet::new(),
            ended: BTreeSet::new(),
            asked: None,
        }
    }
}

impl Answers {
    pub(super) fn expect(&mut self, turn: &str) {
        self.turns.insert(turn.to_owned());
    }

    /// The question and the option that these words choose.
    pub(super) fn chosen(&self, words: &str) -> Option<(String, String)> {
        let asked = self.asked.as_ref()?;
        let option = chosen(words, &asked.options)?;
        Some((asked.item.clone(), option.to_owned()))
    }

    pub(super) fn item(&mut self, item: &DosiItem, floor: &mut Floor, now: Instant) {
        let (id, turn) = (&item.id, &item.turn);
        if *turn < self.since || self.ended.contains(turn) {
            return;
        }
        match &item.body {
            DosiBody::Text {
                text,
                live,
                emotion,
            } => {
                let fed = self.texts.entry(id.clone()).or_default();
                let more = text.get(fed.bytes..).unwrap_or_default();
                let blank = fed.bytes == 0 && text.trim().is_empty();
                if fed.whole || blank || (more.is_empty() && *live) {
                    return;
                }
                fed.bytes = fed.bytes.max(text.len());
                fed.whole = !live;
                floor.answer_text(turn, id, more, *emotion, now);
                if fed.whole {
                    floor.answer_text_end(turn, id);
                }
            }
            DosiBody::Tool {
                status,
                action,
                target,
                ..
            } => {
                let first = self.told.insert(id.clone());
                if *status != DosiToolStatus::Running {
                    return floor.step_ended(id);
                }
                if !first {
                    return;
                }
                floor.answer_step(turn, id, &fillers::step(*action, target.as_ref()), now);
            }
            DosiBody::Question {
                question,
                options,
                answer: None,
                ..
            } => {
                if !self.told.insert(id.clone()) {
                    return;
                }
                self.asked = Some(Asked {
                    item: id.clone(),
                    turn: turn.clone(),
                    options: options.clone(),
                });
                floor.answer_question(turn, &question_aloud(question, options));
            }
            DosiBody::Question { .. } => {
                self.asked.take_if(|asked| asked.item == *id);
                return;
            }
            DosiBody::Notice { tone, .. } => {
                if *tone == DosiTone::Fresh || !self.told.insert(id.clone()) {
                    return;
                }
                if *tone == DosiTone::Stopped {
                    floor.answer_stopped(turn, now);
                } else {
                    floor.answer_text(turn, id, FAILED, None, now);
                    floor.answer_text_end(turn, id);
                }
            }
            DosiBody::Person { .. } | DosiBody::Reasoning { .. } => return,
        }
        self.turns.insert(turn.clone());
    }

    /// A turn that nobody works on any more has said everything.
    pub(super) fn settle(
        &mut self,
        unfinished: impl Fn(&str) -> bool,
        floor: &mut Floor,
        now: Instant,
    ) {
        let (open, ended): (_, BTreeSet<_>) = std::mem::take(&mut self.turns)
            .into_iter()
            .partition(|turn| unfinished(turn));
        self.turns = open;
        for turn in ended {
            self.asked.take_if(|asked| asked.turn == turn);
            floor.answer_ended(&turn, now);
            self.ended.insert(turn);
        }
    }
}

fn question_aloud(question: &str, options: &[String]) -> String {
    let options = &options[..options.len().min(OPTIONS_SAID)];
    let choices = match options {
        [] => return question.to_owned(),
        [only] => only.clone(),
        [first @ .., last] => format!("{}, or {last}", first.join(", ")),
    };
    let question = question.trim_end();
    let ends = question.ends_with(['.', '?', '!', ':']);
    format!("{question}{} {choices}.", if ends { "" } else { "." })
}

fn chosen<'a>(words: &str, options: &'a [String]) -> Option<&'a str> {
    let said = super::judge::words(words);
    // A selected option can type keys and Enter in a terminal.
    if said.is_empty() {
        return None;
    }
    let mut named = options
        .iter()
        .filter(|option| super::judge::words(option) == said);
    let first = named.next()?;
    named.next().is_none().then_some(first.as_str())
}

#[cfg(test)]
#[test]
fn only_a_clear_spoken_choice_can_send_terminal_keys() {
    let options = ["Delete".to_owned(), "Keep".to_owned()];
    assert_eq!(chosen("Delete.", &options), Some("Delete"));
    for said in ["Do not delete.", "Delete or keep?", "What would delete do?"] {
        assert_eq!(chosen(said, &options), None, "{said}");
    }
    let ambiguous = ["Yes".to_owned(), "YES!".to_owned()];
    assert_eq!(chosen("yes", &ambiguous), None);
}
