//! What the person asks agents from a note. A question stays here with its words until the person puts it away.
//! So its answer also comes when the connection broke, or when the notes were closed meanwhile.

mod steps;

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use notes::{Asked, Outcome, Question, ToView};
use tokio::time::Instant;
use tokio_util::sync::DropGuard;
use uuid::Uuid;

use super::targets::chat_of;
use crate::runtime::{
    Client, Lease, Origin, Runtime,
    pipes::{WAY, retry_wait},
};
use crate::{
    Error,
    network::STABLE_CONNECTION,
    text::{Text, language},
};

const MOST_ASKS: usize = 16;

#[derive(Default)]
pub(in crate::runtime) struct Asks {
    open: Vec<Ask>,
}

struct Ask {
    question: Question,
    name: String,
    words: Arc<Words>,
    step: Step,
    /// What the pages hear.
    outcome: Outcome,
    going: Option<Going>,
    /// The picture that came with the answer. Its canvas can be out of reach when a page asks for it.
    picture: Option<(String, Vec<u8>)>,
}

/// The words on their way to the chat of an agent. They go out again under the same name to the same conversation,
/// so they arrive once and nowhere else.
struct Words {
    name: String,
    /// The conversation that they are for, or none when the person took them back before they left. Whoever comes
    /// first decides that.
    conversation: OnceLock<Option<String>>,
    arrived: AtomicBool,
}

/// What a question waits for.
#[derive(Clone)]
enum Step {
    /// The agent gets the words and answers them.
    Answer,
    /// Dosi answers in this turn.
    Turn(String),
    /// The answer is here, but not what the agent showed for it.
    Drawing { text: String, keys: Vec<String> },
    /// The person needs no answer any more, and the chat has to hear so. The pages hear no more of it.
    LetGo,
}

/// What a question needs until it ends.
struct Going {
    lease: Lease,
    /// What runs for it now, and ends with this.
    work: Option<DropGuard>,
    /// The next try waits until `from`. Words that did not reach the agent by `until` stay here, and pictures
    /// that did not come until then stay away.
    from: Instant,
    until: Instant,
    failures: u32,
}

impl Asks {
    fn find(&mut self, id: &str) -> Option<&mut Ask> {
        self.open.iter_mut().find(|ask| ask.question.id == id)
    }

    fn going(&mut self, id: &str) -> Option<&mut Going> {
        self.find(id)?.going.as_mut()
    }

    fn forget(&mut self, id: &str) {
        self.open.retain(|ask| ask.question.id != id);
    }

    /// The bytes of a picture that came with an answer.
    pub(super) fn picture(&self, id: &str) -> Option<&[u8]> {
        let mut pictures = self.open.iter().filter_map(|ask| ask.picture.as_ref());
        let (_, bytes) = pictures.find(|(known, _)| known == id)?;
        Some(bytes)
    }

    /// When to look at them again. A connection that comes is a change, and so is a canvas.
    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        let now = Instant::now();
        let waiting = self.open.iter().filter_map(Ask::waiting);
        let times = waiting.flat_map(|going| [going.from, going.until]);
        times.filter(|at| *at > now).min()
    }
}

impl Ask {
    fn new(question: Question) -> Self {
        Self {
            question,
            name: String::new(),
            words: Words::new(),
            step: Step::Answer,
            outcome: Outcome::Working,
            going: None,
            picture: None,
        }
    }

    /// What it needs, unless something runs for it already or Dosi works on it.
    fn waiting(&self) -> Option<&Going> {
        let going = self.going.as_ref().filter(|going| going.work.is_none());
        going.filter(|_| !matches!(self.step, Step::Turn(_)))
    }

    /// Whether it can go on or end now. The next try can wait, but the end cannot.
    fn is_due(&self, now: Instant) -> bool {
        let late = |going: &Going| going.until <= now && !self.hears();
        let waiting = self.waiting();
        waiting.is_some_and(|going| going.from <= now || late(going))
    }

    /// The agent has the words. Its answer can take as long as it needs.
    fn hears(&self) -> bool {
        matches!(self.step, Step::Answer) && self.words.arrived.load(Ordering::Acquire)
    }
}

impl Words {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            name: Uuid::now_v7().to_string(),
            conversation: OnceLock::new(),
            arrived: AtomicBool::new(false),
        })
    }
}

impl Going {
    fn begin() -> Self {
        let now = Instant::now();
        Self {
            lease: Lease(Client::new(Origin::Command)),
            work: None,
            from: now,
            until: now + WAY,
            failures: 0,
        }
    }

    fn go_on(&mut self, within: Duration) {
        let now = Instant::now();
        (self.work, self.from, self.until) = (None, now, now + within);
        self.failures = 0;
    }

    /// The next try waits a little longer each time, until a connection held.
    fn try_again(&mut self) {
        let held = self.from.elapsed() >= STABLE_CONNECTION;
        self.failures = if held { 0 } else { self.failures + 1 };
        self.from = Instant::now() + retry_wait(self.failures);
    }
}

impl Runtime {
    pub(super) fn tell_asks(&self) {
        if let Some(notebook) = self.notes.state() {
            let asks = self.asks.open.iter();
            let asks = asks.filter(|ask| !matches!(ask.step, Step::LetGo));
            let asks = asks.map(|ask| Asked {
                id: ask.question.id.clone(),
                leaf: ask.question.leaf.clone(),
                session: chat_of(&ask.question.target).map(|(session, ..)| session.to_string()),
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
        if self.asks.find(&id).is_none() {
            // The oldest one that is over makes room.
            let over = self.asks.open.iter().position(|ask| ask.going.is_none());
            if let Some(over) = over.filter(|_| self.asks.open.len() >= MOST_ASKS) {
                let over = self.asks.open.remove(over);
                self.let_go(over);
            }
            self.asks.open.push(Ask::new(question));
            self.begin_asking(&id);
        }
    }

    /// Goes on with a question that nobody answered, or asks somebody else.
    pub(super) fn ask_again(&mut self, id: &str, target: &str) {
        let Some(ask) = self.asks.find(id).filter(|ask| ask.going.is_none()) else {
            return;
        };
        if ask.question.target != target {
            let mut question = ask.question.clone();
            target.clone_into(&mut question.target);
            let before = std::mem::replace(ask, Ask::new(question));
            self.let_go(before);
        }
        self.begin_asking(id);
    }

    /// The person needs it no more.
    pub(super) fn ask_done(&mut self, id: &str) {
        let mut open = self.asks.open.iter();
        if let Some(at) = open.position(|ask| ask.question.id == id) {
            let done = self.asks.open.remove(at);
            self.let_go(done);
            self.tell_asks();
        }
    }

    fn begin_asking(&mut self, id: &str) {
        let going = self.asks.open.iter().filter(|ask| ask.going.is_some());
        let busy = going.count() >= MOST_ASKS;
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        self.note_targets.last = Some(ask.question.target.clone());
        if let Some(target) = self.note_targets.find(&ask.question.target) {
            ask.name.clone_from(&target.name);
        }
        // Whoever has no name was never in the list.
        if ask.name.is_empty() {
            ask.outcome = failed(&Error::NotFound.text());
        } else if busy {
            ask.outcome = failed(&Error::Busy.text());
        } else {
            (ask.going, ask.outcome) = (Some(Going::begin()), Outcome::Working);
        }
        self.tell_asks();
    }

    /// Words that the agent does not have yet come back, and what it does for them alone stops.
    fn let_go(&mut self, mut ask: Ask) {
        match &ask.step {
            // A chat can have them, and has to hear that. Another agent can get the question under its own name.
            Step::Answer if ask.words.conversation.get_or_init(|| None).is_some() => {
                ask.question.id.clone_from(&ask.words.name);
                ask.step = Step::LetGo;
                ask.going.get_or_insert_with(Going::begin).go_on(WAY);
                self.asks.open.push(ask);
            }
            Step::Turn(turn) => {
                if let Err(error) = self.dosi.let_go(turn) {
                    tracing::debug!(%error, "a question from a note was not taken back");
                }
            }
            _ => {}
        }
    }

    /// Somebody signed in or out. What ran before brings its result to nobody now.
    pub(in crate::runtime) fn resume_asks(&mut self) {
        let going = self.asks.open.iter_mut();
        for going in going.filter_map(|ask| ask.going.as_mut()) {
            going.go_on(WAY);
        }
    }

    /// The agent answered or refused the words, so another try needs new ones.
    fn ask_over(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            (ask.step, ask.words) = (Step::Answer, Words::new());
        }
        self.stop_asking(id, outcome);
    }

    /// Another try goes on with the same words.
    fn stop_asking(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            (ask.going, ask.outcome) = (None, outcome);
        }
        self.tell_asks();
    }
}

/// Only this device shows it.
fn failed(why: &Text) -> Outcome {
    Outcome::Failed {
        why: why.in_language(language()),
    }
}
