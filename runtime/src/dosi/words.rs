//! How a step of Dosi reads: in the person's language in an app, and in English for the agent and
//! the command line.

#[cfg(feature = "host")]
use super::DosiQueued;
use super::{DosiAttachment, DosiBody, DosiItem, DosiToolStatus, DosiWords};
#[cfg(feature = "host")]
use crate::text::Language;
use crate::{
    chat::FromNote,
    deeds::{self, Deed, DeedTarget},
    files::is_picture_name,
    paths,
    text::language,
};

impl DosiItem {
    /// The item as an app gets it. The log keeps what happened, not how it reads.
    pub(crate) fn shown(mut self) -> Self {
        if let DosiBody::Person {
            text,
            from_note,
            attachments,
        } = &mut self.body
        {
            take_apart(text, from_note);
            name_pictures(attachments);
        } else if let DosiBody::Tool {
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
impl DosiQueued {
    /// The same for a message that waits.
    pub(super) fn shown(mut self) -> Self {
        take_apart(&mut self.text, &mut self.from_note);
        name_pictures(&mut self.attachments);
        self
    }
}

/// The log has the note below the words, as the agent reads both.
fn take_apart(text: &mut String, from_note: &mut Option<FromNote>) {
    if let (words, Some(note)) = FromNote::apart(text) {
        (*text, *from_note) = (words.to_owned(), Some(note));
    }
}

/// The file of a picture that nobody named has a name that says nothing to a person.
fn name_pictures(files: &mut [DosiAttachment]) {
    let unnamed = files.iter_mut().filter(|file| is_picture_name(&file.name));
    for (number, file) in (1_usize..).zip(unnamed) {
        let name = match number {
            1 => text!("Picture"),
            _ => text!("Picture {number}", number = number),
        };
        file.name = name.in_language(language());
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
