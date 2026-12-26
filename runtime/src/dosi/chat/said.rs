//! What Dosi said to one message.

use super::Chat;
#[cfg(any(test, feature = "phone"))]
use crate::dosi::shared::Shared;
use crate::{
    agents::{Said, Spoken, last_words, no_answer},
    dosi::{DosiBody, DosiTone},
    text::Text,
};

impl Chat {
    /// What another computer answered in a turn, once the log says to its end that it does not wait or run.
    #[cfg(any(test, feature = "phone"))]
    pub(crate) fn said_in(&self, turn: &str) -> Option<(Spoken, Vec<String>)> {
        let read = self.shared.as_ref().is_some_and(Shared::is_read);
        let waits = self.waiting().any(|(item, _)| item.turn == turn);
        (read && !waits && !self.works_on(turn)).then(|| self.said(turn))
    }

    /// The answer of a turn that is over, or why there is none, and the keys of what Dosi showed on its
    /// canvas for it.
    pub(in crate::dosi) fn said(&self, turn: &str) -> (Spoken, Vec<String>) {
        let items = self.items();
        let said = items.iter().filter(|item| item.turn == turn);
        let said = said.map(|item| &item.body).collect::<Vec<_>>();
        let text = last_words(said.iter().map(|body| match body {
            DosiBody::Text { text, .. } => Said::Words(text),
            // Dosi asks something back.
            DosiBody::Question {
                question,
                answer: None,
                ..
            } => Said::Words(question),
            DosiBody::Tool { .. } => Said::Step,
            _ => Said::Nothing,
        }));
        let failure = said.iter().rev().find_map(|body| match body {
            DosiBody::Notice {
                tone: DosiTone::Failed | DosiTone::SignIn | DosiTone::Unsent,
                text,
            } => Some(text.clone().map_or_else(no_answer, Text::verbatim)),
            _ => None,
        });
        let answer = match failure {
            Some(failure) if text.is_empty() => Err(failure),
            None if said.is_empty() => Err(no_answer()),
            _ => Ok(text),
        };
        (answer, self.shown_in(turn))
    }

    fn shown_in(&self, turn: &str) -> Vec<String> {
        let items = self.items();
        let steps = items.iter().filter(|item| item.turn == turn);
        let shown = steps.filter_map(|item| match &item.body {
            DosiBody::Tool {
                target: Some(target),
                ..
            } => target.canvas.as_ref().map(|canvas| canvas.key.clone()),
            _ => None,
        });
        shown.collect()
    }
}
