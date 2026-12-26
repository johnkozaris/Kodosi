//! Whom the person can ask from a note: Dosi, and each agent whose chat shows.

use notes::{Doing, Target, ToView};
use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    agents::{Agent, SessionFace},
    dosi::DosiState,
    protocol::{SessionEntry, SessionStatus},
    terminal::Waiting,
    text::language,
};

const DOSI: &str = "dosi";

/// Those who can be asked now, as the pages know it.
#[derive(Default)]
pub(in crate::runtime) struct Targets {
    dosi: Option<Target>,
    sessions: Vec<Target>,
    /// Whom the person asked last.
    pub(super) last: Option<String>,
}

impl Targets {
    fn all(&self) -> impl Iterator<Item = &Target> {
        self.dosi.iter().chain(&self.sessions)
    }

    pub(super) fn find(&self, id: &str) -> Option<&Target> {
        self.all().find(|target| target.id == id)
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

fn target(entry: &SessionEntry) -> Option<Target> {
    let agent = entry.program.as_deref().and_then(Agent::named)?;
    let chats = entry.face.is_some() && entry.shown_face == SessionFace::Chat;
    let runs = entry.status == SessionStatus::Running && entry.shown.can_open;
    if !entry.is_owner || entry.hidden || !chats || !runs || entry.shown.unreachable {
        return None;
    }
    let computer = entry.shown.host_label.iter();
    let computer = computer.map(|label| label.in_language(language()));
    let about = std::iter::once(agent.label().to_owned()).chain(computer);
    Some(Target {
        id: chat_id(entry, agent),
        session: Some(entry.id.clone()),
        name: entry.name.clone(),
        about: about.collect::<Vec<_>>().join(" · "),
        doing: match entry.waiting {
            _ if entry.working => Doing::Works,
            _ if entry.needs_you => Doing::Waits,
            Some(Waiting::Done) => Doing::Finished,
            _ => Doing::Nothing,
        },
    })
}

impl Runtime {
    /// Tells the pages who can be asked, if that is another answer now.
    pub(in crate::runtime) fn follow_targets(&mut self, sessions: &[SessionEntry]) {
        let sessions = sessions.iter().filter_map(target).collect::<Vec<_>>();
        if self.note_targets.sessions != sessions {
            self.note_targets.sessions = sessions;
            self.tell_targets();
        }
    }

    pub(in crate::runtime) fn follow_dosi(&mut self) {
        let status = self.dosi_status();
        let reached = cfg!(feature = "host") || status.computer.is_some();
        let dosi = (status.takes_messages && reached).then(|| Target {
            id: DOSI.to_owned(),
            session: None,
            name: "Dosi".to_owned(),
            about: status.line.in_language(language()),
            doing: match status.state {
                _ if status.questions > 0 => Doing::Waits,
                DosiState::Working => Doing::Works,
                _ => Doing::Nothing,
            },
        });
        if self.note_targets.dosi != dosi {
            self.note_targets.dosi = dosi;
            self.tell_targets();
        }
    }

    pub(super) fn tell_targets(&self) {
        if let Some(notebook) = self.notes.state() {
            let known = &self.note_targets;
            let last = known.last.clone().filter(|id| known.find(id).is_some());
            let targets = known.all().cloned().collect();
            self.notes.tell(notebook, ToView::Targets { targets, last });
        }
    }
}
