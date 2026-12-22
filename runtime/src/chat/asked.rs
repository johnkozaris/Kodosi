use std::collections::HashMap;

use super::{AskBody, ChatAsk, ToolDetail, ToolState, state::Chat};

/// What an adapter keeps of each question that is open in the chat, by the provider's name for it.
pub(super) struct Asked<T>(HashMap<String, T>);

impl<T> Default for Asked<T> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<T> Asked<T> {
    pub(super) fn get(&self, id: &str) -> Option<&T> {
        self.0.get(id)
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.0.values_mut()
    }

    pub(super) fn find(&self, is: impl Fn(&T) -> bool) -> Option<String> {
        let (id, _) = self.0.iter().find(|(_, about)| is(about))?;
        Some(id.clone())
    }

    pub(super) fn open(
        &mut self,
        chat: &mut Chat,
        id: &str,
        item: Option<String>,
        body: AskBody,
        about: T,
    ) {
        if let Some(item) = &item {
            chat.change_tool(item, |tool| {
                tool.state = ToolState::Asking;
                match &body {
                    AskBody::Question { questions } => {
                        tool.detail = Some(ToolDetail::Question {
                            questions: questions.clone(),
                            answers: Vec::new(),
                        });
                    }
                    AskBody::Plan { text, .. } => {
                        tool.detail = Some(ToolDetail::Plan { text: text.clone() });
                    }
                    AskBody::Permission { .. } | AskBody::Terminal => {}
                }
            });
        }
        self.0.insert(id.to_owned(), about);
        chat.ask(ChatAsk {
            id: id.to_owned(),
            item,
            body,
        });
    }

    /// Ends one question. Its tool goes on in the state and with the answers that `how` gives.
    pub(super) fn settle(
        &mut self,
        chat: &mut Chat,
        id: &str,
        how: impl FnOnce(&T) -> (ToolState, Vec<String>),
    ) -> Vec<String> {
        let Some(about) = self.0.remove(id) else {
            return Vec::new();
        };
        let item = chat
            .asks()
            .iter()
            .find(|open| open.id == id)
            .and_then(|open| open.shown.item.clone());
        if let Some(item) = item {
            let (state, given) = how(&about);
            chat.change_tool(&item, |tool| {
                if tool.state == ToolState::Asking {
                    tool.state = state;
                }
                if let Some(ToolDetail::Question { answers, .. }) = &mut tool.detail
                    && !given.is_empty()
                {
                    *answers = given;
                }
            });
        }
        chat.close_asks(|open| open.id == id)
    }

    pub(super) fn close(&mut self, chat: &mut Chat, over: impl Fn(&T) -> bool) -> Vec<String> {
        let closed = chat.close_asks(|open| self.0.get(&open.id).is_none_or(&over));
        self.0.retain(|_, about| !over(about));
        closed
    }
}
