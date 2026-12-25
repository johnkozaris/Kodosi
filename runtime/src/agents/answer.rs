//! What an agent answers in a turn.

use crate::text::Text;

/// Its answer, or why there is none.
pub(crate) type Spoken = Result<String, Text>;

pub(crate) enum Said<'a> {
    Words(&'a str),
    Step,
    Nothing,
}

/// Its last words in a turn. Before and between its steps an agent only says what it does.
pub(crate) fn last_words<'a>(turn: impl DoubleEndedIterator<Item = Said<'a>>) -> String {
    let mut words = Vec::new();
    for said in turn.rev() {
        match said {
            Said::Words(text) if !text.trim().is_empty() => words.push(text.trim()),
            Said::Step if !words.is_empty() => break,
            _ => {}
        }
    }
    words.reverse();
    words.join("\n\n")
}

pub(crate) fn no_answer() -> Text {
    text!("The agent did not answer.")
}
