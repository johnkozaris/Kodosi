//! Whom the person can ask from a note: Dosi, and each agent whose chat shows.

use notes::{Doing, Target, ToView};
use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    agents::{Agent, SessionFace},
    dosi::DosiState,
    protocol::{SessionEntry, SessionStatus},
    terminal::Waiting,
    text::{Text, language},
};

const DOSI: &str = "dosi";

/// Those who can be asked now, as the pages know it.
#[derive(Default)]
pub(in crate::runtime) struct Targets {
    dosi: Option<Known>,
    sessions: Vec<Known>,
}

/// Somebody who can be asked. A computer knows its agents before an app has said which language it speaks, so the
/// words about them get theirs when the pages hear them.
#[derive(PartialEq)]
struct Known {
    target: Target,
    about: Vec<Text>,
}

impl Targets {
    fn all(&self) -> impl Iterator<Item = &Known> {
        self.dosi.iter().chain(&self.sessions)
    }

    pub(super) fn find(&self, id: &str) -> Option<&Target> {
        let mut targets = self.all().map(|known| &known.target);
        targets.find(|target| target.id == id)
    }
}

impl Known {
    fn told(&self) -> Target {
        let about = self.about.iter().map(|words| words.in_language(language()));
        Target {
            about: about.collect::<Vec<_>>().join(" · "),
            ..self.target.clone()
        }
    }
}

/// Names the chat of this agent in this run of the session, so no words for it reach another one.
fn chat_id(entry: &SessionEntry, agent: Agent) -> String {
    format!("{}:{}:{}", entry.id, entry.incarnation_id, agent.name())
}

/// The session, its run and the agent of a chat, unless it is that of Dosi.
pub(super) fn chat_of(target: &str) -> Option<(Uuid, Uuid, Agent)> {
    let mut parts = target.split(':');
    let mut id = || Uuid::parse_str(parts.next()?).ok();
    Some((id()?, id()?, Agent::named(parts.next()?)?))
}

fn known(entry: &SessionEntry) -> Option<Known> {
    let agent = entry.program.as_deref().and_then(Agent::named)?;
    let chats = entry.face.is_some() && entry.shown_face == SessionFace::Chat;
    let runs = entry.status == SessionStatus::Running && entry.shown.can_open;
    if !entry.is_owner || entry.hidden || !chats || !runs || entry.shown.unreachable {
        return None;
    }
    let target = Target {
        id: chat_id(entry, agent),
        session: Some(entry.id.clone()),
        agent: Some(agent.name().to_owned()),
        name: entry.name.clone(),
        about: String::new(),
        doing: match entry.waiting {
            _ if entry.working => Doing::Works,
            _ if entry.needs_you => Doing::Waits,
            Some(Waiting::Done) => Doing::Finished,
            _ => Doing::Nothing,
        },
    };
    let agent = Text::verbatim(agent.label());
    let about = [agent].into_iter().chain(entry.shown.host_label.clone());
    Some(Known {
        target,
        about: about.collect(),
    })
}

impl Runtime {
    /// Tells the pages who can be asked, if that is another answer now.
    pub(in crate::runtime) fn follow_targets(&mut self, sessions: &[SessionEntry]) {
        let sessions = sessions.iter().filter_map(known).collect::<Vec<_>>();
        if self.note_targets.sessions != sessions {
            self.note_targets.sessions = sessions;
            self.tell_targets();
        }
    }

    pub(in crate::runtime) fn follow_dosi(&mut self) {
        let status = self.dosi_status();
        let reached = cfg!(feature = "host") || status.computer.is_some();
        let dosi = (status.takes_messages && reached).then(|| Known {
            target: Target {
                id: DOSI.to_owned(),
                session: None,
                agent: None,
                name: "Dosi".to_owned(),
                about: String::new(),
                doing: match status.state {
                    _ if status.questions > 0 => Doing::Waits,
                    DosiState::Working => Doing::Works,
                    _ => Doing::Nothing,
                },
            },
            about: vec![status.line],
        });
        if self.note_targets.dosi != dosi {
            self.note_targets.dosi = dosi;
            self.tell_targets();
        }
    }

    pub(super) fn tell_targets(&self) {
        if let Some(notebook) = self.notes.state() {
            let known = &self.note_targets;
            let last = self.asks.last.clone();
            let last = last.filter(|id| known.find(id).is_some());
            let targets = known.all().map(Known::told).collect();
            self.notes.tell(notebook, ToView::Targets { targets, last });
        }
    }
}
