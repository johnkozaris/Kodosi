//! What Dosi said to one message.

use super::Chat;
use crate::{
    agents::{Said, Spoken, last_words, no_answer},
    dosi::{DosiBody, DosiTone, DosiToolStatus},
    text::Text,
};

impl Chat {
    /// The answer of a turn that is over, or why there is none, and the keys of what Dosi showed on its
    /// canvas for it. Nothing while it waits or runs.
    pub(crate) fn said_in(&self, turn: &str) -> Option<(Spoken, Vec<String>)> {
        let waits = self.waiting().any(|(item, _)| item.turn == turn);
        let runs = self.remote().is_some_and(|remote| remote.turn == turn);
        if waits || runs {
            return None;
        }
        let items = self.items();
        let said = items.iter().filter(|item| item.turn == turn);
        let said = said.map(|item| &item.body).collect::<Vec<_>>();
        // Another computer took it, and its first words are still on the way.
        if matches!(said[..], [DosiBody::Person { .. }]) {
            return None;
        }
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
            } => Some(text.clone().map_or_else(no_answer, Text::plain)),
            _ => None,
        });
        let answer = match failure {
            Some(failure) if text.is_empty() => Err(failure),
            None if said.is_empty() => Err(no_answer()),
            _ => Ok(text),
        };
        Some((answer, self.shown_in(turn)))
    }

    fn shown_in(&self, turn: &str) -> Vec<String> {
        let items = self.items();
        let steps = items.iter().filter(|item| item.turn == turn);
        let shown = steps.filter_map(|item| match &item.body {
            DosiBody::Tool {
                target: Some(target),
                status: DosiToolStatus::Done,
                ..
            } => target.canvas.as_ref().map(|canvas| canvas.key.clone()),
            _ => None,
        });
        shown.collect()
    }
}
