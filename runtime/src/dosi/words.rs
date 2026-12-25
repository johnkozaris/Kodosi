//! How a step of Dosi reads: in the person's language in an app, and in English for the agent and
//! the command line.

use super::{DosiBody, DosiItem, DosiToolStatus, DosiWords};
#[cfg(feature = "host")]
use crate::text::Language;
use crate::{
    deeds::{self, Deed, DeedTarget},
    paths,
};

impl DosiItem {
    /// The item as an app gets it. The log keeps what happened, not how it reads.
    pub(crate) fn shown(mut self) -> Self {
        if let DosiBody::Tool {
            action,
            target,
            text,
            status,
            words,
            ..
        } = &mut self.body
        {
            let running = *status == DosiToolStatus::Running;
            let place = target.as_ref().and_then(|target| {
                let file = *action == Deed::Show && target.kind == DeedTarget::File;
                let name = if file {
                    paths::name(&target.value)
                } else {
                    &target.value
                };
                deeds::place(target.kind, name)
            });
            let line = text.as_deref().and_then(|text| text.trim().lines().next());
            let said = deeds::said(*action, running, line);
            *words = Some(DosiWords {
                step: match (line, place) {
                    (None, place) => deeds::step(*action, running, place),
                    (Some(_), None) => said.clone(),
                    (Some(_), Some(place)) => deeds::both((&said).into(), place),
                },
                said,
            });
        }
        self
    }
}

#[cfg(feature = "host")]
impl DosiBody {
    pub(crate) fn deed(&self) -> Option<String> {
        let Self::Tool {
            action,
            target,
            text,
            ..
        } = self
        else {
            return None;
        };
        let place = target.as_ref().and_then(|target| match target.kind {
            DeedTarget::Terminal => Some(format!("the session {}", target.value).into()),
            DeedTarget::Project => Some(format!("the project {}", target.value).into()),
            kind => deeds::place(kind, &target.value),
        });
        let step = deeds::step(*action, false, place).in_language(Language::English);
        Some(match text {
            Some(text) => format!("{step}: {text}"),
            None => step,
        })
    }
}
