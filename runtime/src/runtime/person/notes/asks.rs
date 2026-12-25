//! What the person asks agents from a note. Each question stays here until the person needs it no
//! more, so its answer also comes when the connection broke, or when the notes were closed meanwhile.

use std::{collections::HashSet, time::Duration};

use base64::Engine as _;
use bytes::Bytes;
use notes::{Artwork, Asked, Outcome, Question, ToView};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::targets::{DOSI, chat_id, session_of};
use crate::runtime::{
    Client, Lease, Origin, Runtime,
    person::dosi::keep_all,
    pipes::{Missed, Prompt, answer, give, retry_wait},
};
use crate::{
    Error, Result,
    agents::{Agent, Spoken, no_answer},
    dosi::{DosiAttachment, DosiComputer},
    files::Attached,
    ids::parse_id,
    pipe::{BASE64, PipeEnds},
    terminal,
    text::Text,
};

const MOST_ASKS: usize = 16;
/// How long the computer of an agent has to connect before a question goes out to it.
const CONNECT_WAIT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(in crate::runtime) struct Asks {
    open: Vec<Ask>,
}

struct Ask {
    question: Question,
    name: String,
    outcome: Outcome,
    /// How it goes on, until there is an answer or none will come.
    going: Option<Going>,
}

struct Going {
    /// What the chat of the agent knows the words by.
    message: String,
    to: To,
    /// Where the agent shows what it draws, and what lay there before.
    canvas: Option<Uuid>,
    before: HashSet<String>,
    step: Step,
    /// The words go out until then, or not at all.
    until: Instant,
    failures: u32,
    /// Keeps the session of another computer connected.
    _lease: Lease,
    /// Nobody needs the answer any more.
    ended: CancellationToken,
    _ends: DropGuard,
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

#[derive(PartialEq, Eq)]
enum Step {
    /// The next connection takes it on. `given` says whether the agent has the words.
    Waits {
        from: Instant,
        given: bool,
    },
    Runs,
    /// Dosi answers in this turn.
    Turn(String),
}

/// How a connection to a chat ended.
enum Heard {
    Lost { given: bool },
    Failed(Text),
    Sent,
    Answered(Spoken),
}

impl Asks {
    fn find(&mut self, id: &str) -> Option<&mut Ask> {
        self.open.iter_mut().find(|ask| ask.question.id == id)
    }

    /// The question, if it still goes on under the same words.
    fn going(&mut self, id: &str, message: &str) -> Option<&mut Going> {
        let going = self.find(id)?.going.as_mut()?;
        (going.message == message).then_some(going)
    }

    pub(in crate::runtime) fn due(&self) -> Option<Instant> {
        let going = self.open.iter().filter_map(|ask| ask.going.as_ref());
        let due = going.filter_map(|going| match going.step {
            Step::Waits { from, given } if given || from > Instant::now() => Some(from),
            Step::Waits { .. } => Some(going.until),
            _ => None,
        });
        due.min()
    }
}

async fn attached(ink: Option<String>) -> Result<Attached> {
    let reading = tokio::task::spawn_blocking(move || {
        let ink = ink.map(|ink| BASE64.decode(ink)).transpose();
        let ink = ink.map_err(|error| Error::Invalid(error.to_string()))?;
        Attached::new(ink.map(Bytes::from).into_iter().collect(), Vec::new())
    });
    let unread = |error| Error::Other(format!("The ink was not read: {error}"));
    reading.await.map_err(unread)?
}

/// Takes a question on over one connection: gives the agent the words that it does not have yet, and
/// hears its answer.
async fn converse(
    opening: terminal::Answer<PipeEnds>,
    question: Question,
    message: String,
    agent: Agent,
    given: bool,
) -> Heard {
    let Ok(mut chat) = opening.await else {
        return Heard::Lost { given };
    };
    if !given {
        let prompt = Prompt {
            id: message.clone(),
            agent,
            text: question.text,
            attached: match attached(question.ink).await {
                Ok(attached) => attached,
                Err(error) => return Heard::Failed(error.text()),
            },
        };
        match give(&mut chat, &prompt).await {
            Ok(()) if question.waits => {}
            Ok(()) => return Heard::Sent,
            Err(Missed::Refused(why)) => return Heard::Failed(why),
            // The next try brings the same message, which arrives once.
            Err(Missed::Unsent | Missed::Unconfirmed) => return Heard::Lost { given: false },
        }
    }
    let answer = answer(&mut chat, &message).await;
    answer.map_or(Heard::Lost { given: true }, Heard::Answered)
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
        // A page shows how far its last question is.
        let open = &mut self.asks.open;
        open.retain(|ask| ask.going.is_some() || ask.question.leaf != question.leaf);
        let finished = open.iter().position(|ask| ask.going.is_none());
        if open.len() >= MOST_ASKS
            && let Some(oldest) = finished
        {
            open.remove(oldest);
        }
        let room = open.len() < MOST_ASKS;
        let target = self.note_targets.find(&question.target);
        self.asks.open.push(Ask {
            name: target.map_or_default(|target| target.name.clone()),
            question,
            outcome: failed(&Error::Busy.text()),
            going: None,
        });
        if room {
            self.ask_again(&id);
        } else {
            self.tell_asks();
        }
    }

    pub(super) fn ask_again(&mut self, id: &str) {
        let Some(ask) = self.asks.find(id).filter(|ask| ask.going.is_none()) else {
            return;
        };
        let target = ask.question.target.clone();
        let going = self.begin_asking(&target);
        if let Some(ask) = self.asks.find(id) {
            (ask.going, ask.outcome) = match going {
                Ok(going) => (Some(going), Outcome::Working),
                Err(error) => (None, failed(&error.text())),
            };
        }
        self.tell_asks();
    }

    pub(super) fn ask_done(&mut self, id: &str) {
        self.asks.open.retain(|ask| ask.question.id != id);
        self.tell_asks();
    }

    /// Somebody signed in or out. What went on before that brings its result to nobody now.
    pub(in crate::runtime) fn lose_asks(&mut self) {
        for ask in &mut self.asks.open {
            if ask.going.take().is_some() {
                ask.outcome = failed(&out_of_reach(&ask.name));
            }
        }
        self.tell_asks();
    }

    fn begin_asking(&mut self, target: &str) -> Result<Going> {
        self.note_targets.find(target).ok_or(Error::NotFound)?;
        let lease = Lease(Client::new(Origin::Command));
        let (to, canvas) = if target == DOSI {
            let computer = self.dosi_elsewhere();
            let device = computer.as_ref().map(|computer| computer.device.as_str());
            let canvas = self.dosi_canvas_of(device);
            (To::Dosi(computer), canvas)
        } else {
            let id = parse_id(session_of(target).unwrap_or_default())?;
            let entry = self.entry(id).ok_or(Error::NotFound)?;
            let agent = entry.program.as_deref().and_then(Agent::named);
            let agent = agent.filter(|agent| chat_id(&entry, *agent) == target);
            let to = To::Session {
                id,
                run: parse_id(&entry.incarnation_id)?,
                agent: agent.ok_or(Error::NotFound)?,
            };
            (to, Some(id))
        };
        if let Some(canvas) = canvas {
            self.keep_connected(canvas, &lease.0)?;
        }
        let there = self.pictures().into_iter();
        let there = there.filter(|picture| Some(picture.session) == canvas);
        let now = Instant::now();
        let ended = CancellationToken::new();
        Ok(Going {
            message: Uuid::now_v7().to_string(),
            to,
            canvas,
            before: there.map(|picture| picture.artwork.id).collect(),
            step: Step::Waits {
                from: now,
                given: false,
            },
            until: now + CONNECT_WAIT,
            failures: 0,
            _lease: lease,
            _ends: ended.clone().drop_guard(),
            ended,
        })
    }

    /// Takes on every question that waits for a connection, if there is one now.
    pub(in crate::runtime) fn tend_asks(&mut self) {
        let now = Instant::now();
        let waits = |ask: &Ask| {
            let going = ask.going.as_ref()?;
            match going.step {
                Step::Waits { from, given } if from <= now => {
                    let late = !given && going.until <= now;
                    let late = late.then(|| out_of_reach(&ask.name));
                    Some((ask.question.id.clone(), given, late))
                }
                _ => None,
            }
        };
        let due = self.asks.open.iter().filter_map(waits);
        for (id, given, late) in due.collect::<Vec<_>>() {
            let ended = match late {
                Some(late) => Some(late),
                None => self
                    .go_on_asking(&id, given)
                    .err()
                    .map(|error| error.text()),
            };
            if let Some(why) = ended {
                self.ask_ended(&id, failed(&why));
            }
        }
    }

    /// Without a connection it goes on waiting.
    fn go_on_asking(&mut self, id: &str, given: bool) -> Result<()> {
        let Some(going) = self.asks.find(id).and_then(|ask| ask.going.as_ref()) else {
            return Ok(());
        };
        let (message, ended) = (going.message.clone(), going.ended.clone());
        let step = match going.to.clone() {
            To::Dosi(computer) => return self.ask_dosi(id, message, computer),
            To::Session {
                id: session,
                run,
                agent,
            } => {
                self.check_incarnation(session, run)?;
                let opening = self.job_capacity().and_then(|()| self.open_chat(session));
                match (opening, self.asks.find(id)) {
                    (Ok(opening), Some(ask)) => {
                        let question = ask.question.clone();
                        let talk = converse(opening, question, message.clone(), agent, given);
                        let talk = async move { ended.run_until_cancelled(talk).await };
                        let id = id.to_owned();
                        self.spawn_for_person(talk, move |runtime, heard| {
                            if let Some(heard) = heard {
                                runtime.ask_heard(&id, &message, heard);
                            }
                        });
                        Step::Runs
                    }
                    (Err(_), _) if given => Step::Waits {
                        from: Instant::now() + retry_wait(1),
                        given,
                    },
                    _ => return Ok(()),
                }
            }
        };
        if let Some(going) = self.asks.find(id).and_then(|ask| ask.going.as_mut()) {
            going.step = step;
        }
        Ok(())
    }

    fn ask_dosi(
        &mut self,
        id: &str,
        message: String,
        computer: Option<DosiComputer>,
    ) -> Result<()> {
        let Some(question) = self.asks.find(id).map(|ask| &ask.question) else {
            return Ok(());
        };
        if question.ink.is_none() {
            let text = question.text.clone();
            let asked = self.dosi_asked(&text, Vec::new(), computer)?;
            self.dosi_took(id, &message, asked);
            return Ok(());
        }
        let device = computer.as_ref().map(|computer| computer.device.as_str());
        let files = self.job_capacity().and_then(|()| self.dosi_files(device));
        let (Ok((_, keep)), Some(ask)) = (files, self.asks.find(id)) else {
            return Ok(());
        };
        let ink = ask.question.ink.clone();
        if let Some(going) = &mut ask.going {
            going.step = Step::Runs;
        }
        let id = id.to_owned();
        let keeping = async move { keep_all(keep, attached(ink).await?).await };
        self.spawn_for_person(keeping, move |runtime, files| {
            runtime.dosi_drawing_ready(&id, &message, files);
        });
        Ok(())
    }

    fn dosi_asked(
        &mut self,
        text: &str,
        files: Vec<DosiAttachment>,
        computer: Option<DosiComputer>,
    ) -> Result<Step> {
        let turn = self.dosi.send(text, files, None, computer, None)?;
        Ok(Step::Turn(turn))
    }

    fn dosi_drawing_ready(&mut self, id: &str, message: &str, files: Result<Vec<DosiAttachment>>) {
        let Some(To::Dosi(computer)) = self.asks.going(id, message).map(|going| going.to.clone())
        else {
            return;
        };
        let text = self
            .asks
            .find(id)
            .map_or_default(|ask| ask.question.text.clone());
        match files.and_then(|files| self.dosi_asked(&text, files, computer)) {
            Ok(asked) => self.dosi_took(id, message, asked),
            Err(error) => self.ask_ended(id, failed(&error.text())),
        }
    }

    /// Dosi has the words. A question that waits for no answer is over with that.
    fn dosi_took(&mut self, id: &str, message: &str, asked: Step) {
        if let Some(going) = self.asks.going(id, message) {
            going.step = asked;
        }
        if self.asks.find(id).is_some_and(|ask| !ask.question.waits) {
            self.ask_ended(id, Outcome::Sent);
        }
    }

    /// Something in the conversation with Dosi changed, so an answer can be there.
    pub(in crate::runtime) fn hear_dosi(&mut self) {
        let turns = self.asks.open.iter().filter_map(|ask| {
            let going = ask.going.as_ref()?;
            let Step::Turn(turn) = &going.step else {
                return None;
            };
            let said = self.dosi.said_in(turn)?;
            Some((ask.question.id.clone(), said))
        });
        for (id, said) in turns.collect::<Vec<_>>() {
            self.ask_answered(&id, said);
        }
    }

    fn ask_heard(&mut self, id: &str, message: &str, heard: Heard) {
        let Some(going) = self.asks.going(id, message) else {
            return;
        };
        match heard {
            Heard::Lost { given } => {
                going.failures += 1;
                going.step = Step::Waits {
                    from: Instant::now() + retry_wait(going.failures),
                    given,
                };
            }
            Heard::Failed(why) => self.ask_ended(id, failed(&why)),
            Heard::Sent => self.ask_ended(id, Outcome::Sent),
            Heard::Answered(said) => self.ask_answered(id, said),
        }
    }

    fn ask_answered(&mut self, id: &str, said: Spoken) {
        let outcome = match said {
            Ok(text) => match self.drawn_for(id) {
                None if text.is_empty() => failed(&no_answer()),
                artwork => Outcome::Answered { text, artwork },
            },
            Err(why) => failed(&why),
        };
        self.ask_ended(id, outcome);
    }

    /// What the agent showed on its canvas since it was asked, a drawing before a picture. It belongs to
    /// this question then, and to no other one.
    fn drawn_for(&mut self, id: &str) -> Option<Artwork> {
        let pictures = self.pictures().into_iter();
        let going = self.asks.find(id)?.going.as_ref()?;
        let canvas = going.canvas;
        let drawn = pictures
            .filter(|picture| Some(picture.session) == canvas)
            .map(|picture| picture.artwork)
            .filter(|artwork| !going.before.contains(&artwork.id))
            .min_by_key(|artwork| !artwork.name.to_ascii_lowercase().ends_with(".ink.svg"))?;
        let others = self.asks.open.iter_mut();
        for other in others.filter_map(|ask| ask.going.as_mut()) {
            if other.canvas == canvas {
                other.before.insert(drawn.id.clone());
            }
        }
        Some(drawn)
    }

    fn ask_ended(&mut self, id: &str, outcome: Outcome) {
        if let Some(ask) = self.asks.find(id) {
            (ask.going, ask.outcome) = (None, outcome);
        }
        self.tell_asks();
        let sent = |ask: &Ask| ask.outcome == Outcome::Sent;
        self.asks.open.retain(|ask| !sent(ask));
    }
}

fn failed(why: &Text) -> Outcome {
    Outcome::Failed {
        why: why.to_string(),
    }
}

fn out_of_reach(name: &str) -> Text {
    text!("Kodosi could not reach {name}. Try again.", name = name)
}
