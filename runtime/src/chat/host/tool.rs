//! The steps of an agent, and the words that say what each one does.

use super::{
    MOST_OUTPUT, MOST_TARGET, MOST_TEXT,
    cut::{ends_of, start_of},
};
use crate::{
    chat::{
        questions::ChatQuestion,
        steps::{ChatStep, ChatTool, ToolDetail, ToolKind, ToolState},
    },
    deeds::{Deed, step},
    text::Text,
};

impl ToolDetail {
    pub(super) fn command(command: &str) -> Self {
        Self::Command {
            command: start_of(command, MOST_OUTPUT).to_owned(),
            output: String::new(),
            background: false,
        }
    }

    pub(super) fn output(output: &str) -> Self {
        let text = ends_of(output, MOST_OUTPUT);
        Self::Output { text }
    }

    pub(super) fn plan(plan: &str) -> Self {
        let text = start_of(plan, MOST_TEXT).to_owned();
        Self::Plan { text }
    }

    pub(super) const fn questions(questions: Vec<ChatQuestion>) -> Self {
        let answers = Vec::new();
        Self::Question { questions, answers }
    }

    pub(super) fn helper(name: &str) -> Self {
        Self::Agent {
            name: start_of(name, MOST_TARGET).to_owned(),
            steps: 0,
            doing: None,
            said: String::new(),
            children: Vec::new(),
        }
    }
}

impl ToolKind {
    const fn action(self) -> Deed {
        match self {
            Self::Command => Deed::Run,
            Self::Read => Deed::Read,
            Self::Edit => Deed::Edit,
            Self::Write => Deed::Write,
            Self::Search => Deed::Search,
            Self::Web => Deed::Fetch,
            Self::Agent => Deed::Delegate,
            Self::Plan => Deed::Plan,
            Self::Skill | Self::Question | Self::Other => Deed::Other,
        }
    }
}

impl ChatTool {
    pub(super) fn new(name: &str, kind: ToolKind, state: ToolState) -> Self {
        Self {
            name: start_of(name, MOST_TARGET).to_owned(),
            kind,
            state,
            target: String::new(),
            detail: None,
            pictures: Vec::new(),
            picture_target: String::new(),
            words: None,
            caption: None,
        }
    }

    pub(super) fn in_background(&self) -> bool {
        matches!(
            self.detail,
            Some(ToolDetail::Command {
                background: true,
                ..
            })
        )
    }

    pub(super) fn end_turn(&mut self, commands_continue: bool) {
        if let Some(ToolDetail::Command { background, .. }) = &mut self.detail {
            *background = commands_continue && self.state == ToolState::Running;
            if *background {
                return;
            }
        }
        self.state = ToolState::Stopped;
    }

    /// The step, as the row of its helper shows it.
    pub(super) fn doing(&self) -> ChatStep {
        ChatStep {
            kind: self.kind,
            target: self.target.clone(),
        }
    }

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
                match (
                    questions.first().map(|first| &first.question),
                    answers.first(),
                ) {
                    (Some(question), Some(answer)) if question.ends_with(char::is_alphanumeric) => {
                        return text!("{question}: {answer}", question = question, answer = answer);
                    }
                    (Some(question), Some(answer)) => {
                        return Text::verbatim(format!("{question} {answer}"));
                    }
                    (Some(question), None) => return Text::verbatim(question),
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
        let looks_for = self.kind == ToolKind::Web && !what.is_empty() && !what.contains("://");
        step(
            if looks_for {
                Deed::Search
            } else {
                self.kind.action()
            },
            self.state.is_open(),
            (!what.is_empty()).then(|| what.into()),
        )
    }
}
