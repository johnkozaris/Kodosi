//! The words of a step in the session chat.

use super::{ChatTool, ToolDetail, ToolKind};
use crate::{deeds::step, dosi::DosiAction, text::Text};

impl ToolKind {
    const fn action(self) -> DosiAction {
        match self {
            Self::Command => DosiAction::Run,
            Self::Read => DosiAction::Read,
            Self::Edit => DosiAction::Edit,
            Self::Write => DosiAction::Write,
            Self::Search => DosiAction::Search,
            Self::Web => DosiAction::Fetch,
            Self::Agent => DosiAction::Delegate,
            Self::Plan => DosiAction::Plan,
            Self::Skill | Self::Question | Self::Other => DosiAction::Other,
        }
    }
}

impl ChatTool {
    /// Gives the step its words, and the pictures it only named theirs.
    pub(crate) fn say(&mut self) {
        self.words = Some(self.says());
        self.caption = (!self.picture_target.is_empty()).then(|| {
            step(
                self.kind.action(),
                false,
                Some((&self.picture_target).into()),
            )
        });
    }

    fn says(&self) -> Text {
        match &self.detail {
            Some(ToolDetail::Mcp { server, tool, .. }) => {
                let named = [server.as_str(), tool.as_str()];
                let named = named.into_iter().filter(|name| !name.is_empty());
                let words = named.collect::<Vec<_>>().join(" / ");
                if !words.is_empty() {
                    return Text::verbatim(words);
                }
            }
            Some(ToolDetail::Question { questions, answers })
                if self.kind == ToolKind::Question =>
            {
                match (questions.first(), answers.first()) {
                    (Some(first), Some(answer)) => {
                        return text!(
                            "{question}: {answer}",
                            question = &first.question,
                            answer = answer
                        );
                    }
                    (Some(first), None) => return Text::verbatim(&first.question),
                    (None, _) => {}
                }
            }
            _ => {}
        }
        let target = self.target.lines().next().unwrap_or_default();
        let named = matches!(self.kind, ToolKind::Skill | ToolKind::Other);
        let what = if target.is_empty() && named {
            &self.name
        } else {
            target
        };
        step(
            self.kind.action(),
            self.state.is_open(),
            (!what.is_empty()).then(|| what.into()),
        )
    }
}
