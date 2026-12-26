//! What the person asks agents from a note. A question stays here until the person puts it away, or asks
//! another one where its answer shows. So the answer also comes when the connection broke, or when the notes
//! were closed meanwhile.

mod steps;

use std::time::Duration;

use notes::{Artwork, Asked, Outcome, Question, ToView};
use tokio::time::Instant;
use tokio_util::sync::DropGuard;
use uuid::Uuid;

use super::targets::{DOSI, chat_id, session_of};
use crate::runtime::{Client, Lease, Origin, Runtime, pipes::take_back};
use crate::{
    Error, Result,
    agents::{Agent, no_answer},
    dosi::DosiComputer,
    ids::parse_id,
    text::Text,
};

const MOST_ASKS: usize = 16;
/// How long the computer of an agent has to connect before a question goes out to it.
const CONNECT_WAIT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(in crate::runtime) struct Asks {
    open: Vec<Ask>,
    /// Numbers what runs for the questions, so that an end that comes late changes nothing.
    works: u64,
}

struct Ask {
    question: Question,
    name: String,
    outcome: Outcome,
    /// What the chat of the agent knows the words by. Until the agent answers or refuses them, they go out
    /// again under this name, so they arrive once.
    message: Option<String>,
    /// How it goes on, until there is an answer or none will come.
    going: Option<Going>,
    /// The picture that came with the answer. Its canvas can be out of reach when a page asks for it.
    picture: Option<(String, Vec<u8>)>,
}

struct Going {
    to: To,
    /// Where the agent shows what it draws, once that is known. It stays connected as long as the lease.
    canvas: Option<Uuid>,
    lease: Lease,
    step: Step,
    /// The step waits until `from`. Words that are not out by `until` stay here, and so do pictures that did not
    /// come until then stay away.
    from: Instant,
    until: Instant,
    failures: u32,
}

#[derive(Clone)]
enum To {
    Session {
        id: Uuid,
        run: Uuid,
        agent: Agent,
    },
    /// On this computer, or on another one.
    Dosi(Option<DosiComputer>),
}

enum Step {
    /// The agent does not have the words.
    Give,
    /// The agent has the words, and its chat tells the answer.
    Hear,
    /// The answer is here, but not what the agent showed for it.
    Bring { text: String, keys: Vec<String> },
    /// Dosi answers in this turn.
    Turn(String),
    /// Something runs for it, which ends with this step.
    Works { number: u64, _ends: DropGuard },
}

impl Asks {
    fn find(&mut self, id: &str) -> Option<&mut Ask> {
        self.open.iter_mut().find(|ask| ask.question.id == id)
    }

    fn going(&mut self, id: &str) -> Option<&mut Going> {
        self.find(id)?.going.as_mut()
    }

    /// The bytes of a picture that came with an answer.
    pub(super) fn picture(&self, id: &str) -> Option<&[u8]> {
        let mut pictures = self.open.iter().filter_map(|ask| ask.picture.as_ref());
        let (_, bytes) = pictures.find(|(known, _)| known == id)?;
        Some(bytes)
    }

    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        let going = self.open.iter().filter_map(|ask| ask.going.as_ref());
        let due = going.filter_map(|going| match going.step {
            Step::Turn(_) | Step::Works { .. } => None,
            _ if going.from > Instant::now() => Some(going.from),
            // A connection that comes is a change, and so is a canvas.
            Step::Give | Step::Bring { .. } => Some(going.until),
            Step::Hear => None,
        });
        due.min()
    }
}

impl Going {
    fn go_on(&mut self, step: Step, within: Duration) {
        let now = Instant::now();
        (self.step, self.from, self.until) = (step, now, now + within);
        self.failures = 0;
    }
}

impl Runtime {
    pub(super) fn tell_asks(&self) {
        if let Some(notebook) = self.notes.state() {
            let asks = self.asks.open.iter().map(|ask| Asked {
                id: ask.question.id.clone(),
                leaf: ask.question.leaf.clone(),
                session: session_of(&ask.question.target).map(str::to_owned),
                name: ask.name.clone(),
                sketch: ask.question.sketch.clone(),
                state: ask.outcome.clone(),
            });
            let asks = asks.collect();
            self.notes.tell(notebook, ToView::Asks { asks });
        }
    }

    pub(super) fn ask_from_note(&mut self, question: Question) {
        let id = question.id.clone();
        if self.asks.find(&id).is_some() {
            return;
        }
        let open = &mut self.asks.open;
        // A page shows its last question, and the new one takes that place. An answer that nobody saw yet stays.
        let here = |ask: &Ask| ask.question.waits && ask.question.leaf == question.leaf;
        if question.waits
            && let Some(last) = open.iter().rposition(here)
            && open[last].going.is_none()
        {
            open.remove(last);
        }
        if open.len() >= MOST_ASKS
            && let Some(oldest) = open.iter().position(|ask| ask.going.is_none())
        {
            open.remove(oldest);
        }
        let room = open.len() < MOST_ASKS;
        let target = question.target.clone();
        self.note_targets.last = Some(target.clone());
        let known = self.note_targets.find(&target);
        self.asks.open.push(Ask {
            name: known.map_or_default(|target| target.name.clone()),
            question,
            outcome: failed(&Error::Busy.text()),
            message: None,
            going: None,
            picture: None,
        });
        if room {
            self.ask_again(&id, &target);
        } else {
            self.tell_asks();
        }
    }

    pub(super) fn ask_again(&mut self, id: &str, target: &str) {
        if self.asks.find(id).is_none_or(|ask| ask.going.is_some()) {
            return;
        }
        let going = self.begin_asking(target);
        let known = self.note_targets.find(target);
        let name = known.map(|target| target.name.clone());
        if let Some(ask) = self.asks.find(id) {
            target.clone_into(&mut ask.question.target);
            ask.name = name.unwrap_or_else(|| ask.name.clone());
            ask.picture = None;
            (ask.going, ask.outcome) = match going {
                Ok(going) => (Some(going), Outcome::Working),
                Err(error) => (None, failed(&error.text())),
            };
        }
        self.tell_asks();
    }

    /// The person needs it no more. Words that still wait for the agent come back.
    pub(super) fn ask_done(&mut self, id: &str) {
        let mut open = self.asks.open.iter();
        let Some(at) = open.position(|ask| ask.question.id == id) else {
            return;
        };
        let Ask { message, going, .. } = self.asks.open.remove(at);
        self.tell_asks();
        let Some(Going {
            to, step, lease, ..
        }) = going
        else {
            return;
        };
        let taken = match (to, step, message) {
            (To::Dosi(_), Step::Turn(turn), _) => self.dosi.take_back(&turn).map(drop),
            (To::Session { id, .. }, step, Some(message)) => {
                drop(step);
                self.open_chat(id).map(|opening| {
                    let taking = async move {
                        if let Ok(mut chat) = opening.await {
                            take_back(&mut chat, &message).await;
                        }
                    };
                    self.spawn_for_person(taking, move |_, ()| drop(lease));
                })
            }
            _ => Ok(()),
        };
        if let Err(error) = taken {
            tracing::debug!(%error, "a question from a note was not taken back");
        }
    }

    /// Somebody signed in or out. What ran before that brings its result to nobody now, so it begins again.
    pub(in crate::runtime) fn resume_asks(&mut self) {
        let going = self.asks.open.iter_mut();
        for going in going.filter_map(|ask| ask.going.as_mut()) {
            if matches!(going.step, Step::Works { .. }) {
                going.go_on(Step::Give, CONNECT_WAIT);
            }
        }
    }

    fn begin_asking(&mut self, target: &str) -> Result<Going> {
        self.note_targets.find(target).ok_or(Error::NotFound)?;
        let to = if target == DOSI {
            To::Dosi(self.dosi_elsewhere())
        } else {
            let id = parse_id(session_of(target).unwrap_or_default())?;
            let entry = self.entry(id).ok_or(Error::NotFound)?;
            let agent = entry.program.as_deref().and_then(Agent::named);
            let agent = agent.filter(|agent| chat_id(&entry, *agent) == target);
            To::Session {
                id,
                run: parse_id(&entry.incarnation_id)?,
                agent: agent.ok_or(Error::NotFound)?,
            }
        };
        let now = Instant::now();
        Ok(Going {
            to,
            canvas: None,
            lease: Lease(Client::new(Origin::Command)),
            step: Step::Give,
            from: now,
            until: now + CONNECT_WAIT,
            failures: 0,
        })
    }

    /// The words did not get out in time. Nobody knows whether the agent has them, so they keep their name.
    fn out_of_reach(&mut self, id: &str) {
        let name = self.asks.find(id).map(|ask| ask.name.clone());
        let name = name.unwrap_or_default();
        let why = text!("Kodosi could not reach {name}. Try again.", name = name);
        self.end_ask(id, failed(&why));
    }

    fn ask_ended(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            ask.message = None;
        }
        self.end_ask(id, outcome);
    }

    fn end_ask(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            (ask.going, ask.outcome) = (None, outcome);
        }
        self.tell_asks();
        let sent = |ask: &Ask| ask.outcome == Outcome::Sent;
        self.asks.open.retain(|ask| !sent(ask));
    }
}

fn answered(text: String, artwork: Option<Artwork>) -> Outcome {
    if text.is_empty() && artwork.is_none() {
        return failed(&no_answer());
    }
    Outcome::Answered { text, artwork }
}

fn failed(why: &Text) -> Outcome {
    Outcome::Failed {
        why: why.to_string(),
    }
}
