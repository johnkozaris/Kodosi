//! What the person asks agents from a note. Each question stays here until the person needs it no
//! more, so its answer also comes when the connection broke, or when the notes were closed meanwhile.

use std::{collections::HashSet, time::Duration};

use base64::Engine as _;
use bytes::Bytes;
use notes::{Artwork, Asked, Doing, Outcome, Question, Target, ToView};
use tokio::time::Instant;
use uuid::Uuid;

use crate::runtime::{
    Client, Lease, Origin, Runtime,
    person::dosi::keep_all,
    pipes::{Prompt, answer, give, retry_wait},
};
use crate::{
    Error, Result,
    agents::{Agent, SessionFace, Spoken, no_answer},
    dosi::{DosiAttachment, DosiComputer, DosiState},
    files::Attached,
    ids::parse_id,
    pipe::{BASE64, PipeEnds},
    protocol::{SessionEntry, SessionStatus},
    terminal::{self, Waiting},
    text::Text,
};

const MOST_ASKS: usize = 16;
/// How long the computer of an agent has to connect before a question goes out to it.
const CONNECT_WAIT: Duration = Duration::from_secs(30);
const DOSI: &str = "dosi";

#[derive(Default)]
pub(in crate::runtime) struct Asks {
    open: Vec<Ask>,
    /// Who can be asked now, as the pages know it.
    dosi: Option<Target>,
    sessions: Vec<Target>,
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
    until: Instant,
    failures: u32,
    /// Keeps the session of another computer connected.
    _lease: Lease,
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
    Failed(Error),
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

    fn targets(&self) -> Vec<Target> {
        self.dosi.iter().chain(&self.sessions).cloned().collect()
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

/// Names the chat of this agent in this run of the session, so no words for it reach another one.
fn chat_id(entry: &SessionEntry, agent: Agent) -> String {
    format!("{}:{}:{}", entry.id, entry.incarnation_id, agent.name())
}

fn target(entry: &SessionEntry) -> Option<Target> {
    let agent = entry.program.as_deref().and_then(Agent::named)?;
    let chats = entry.face.is_some() && entry.shown_face == SessionFace::Chat;
    let runs = entry.status == SessionStatus::Running && entry.shown.can_open;
    if !entry.is_owner || entry.hidden || !chats || !runs || entry.shown.unreachable {
        return None;
    }
    let computer = entry.shown.host_label.iter().map(Text::to_string);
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
                Err(error) => return Heard::Failed(error),
            },
        };
        match give(&mut chat, &prompt).await {
            Ok(()) if question.waits => {}
            Ok(()) => return Heard::Sent,
            Err(error @ Error::Refused(_)) => return Heard::Failed(error),
            // Nobody knows whether they arrived. The next try brings the same message.
            Err(_) => return Heard::Lost { given: false },
        }
    }
    let answer = answer(&mut chat, &message).await;
    answer.map_or(Heard::Lost { given: true }, Heard::Answered)
}

impl Runtime {
    /// Tells the pages who can be asked, if that is another answer now.
    pub(in crate::runtime) fn follow_targets(&mut self, sessions: &[SessionEntry]) {
        let sessions = sessions.iter().filter_map(target).collect::<Vec<_>>();
        if self.asks.sessions != sessions {
            self.asks.sessions = sessions;
            self.tell_targets();
        }
    }

    pub(in crate::runtime) fn follow_dosi(&mut self) {
        let status = self.dosi.status();
        let dosi = status.takes_messages.then(|| Target {
            id: DOSI.to_owned(),
            session: None,
            name: "Dosi".to_owned(),
            about: status.line.to_string(),
            doing: match status.state {
                _ if status.questions > 0 => Doing::Waits,
                DosiState::Working => Doing::Works,
                _ => Doing::Nothing,
            },
        });
        if self.asks.dosi != dosi {
            self.asks.dosi = dosi;
            self.tell_targets();
        }
    }

    pub(super) fn tell_targets(&self) {
        if let Some(notebook) = self.notes.state() {
            let targets = self.asks.targets();
            self.notes.tell(notebook, ToView::Targets { targets });
        }
    }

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
        if self.asks.open.len() == MOST_ASKS {
            self.asks.open.remove(0);
        }
        let target = |target: &Target| target.id == question.target;
        self.asks.open.push(Ask {
            name: self
                .asks
                .targets()
                .into_iter()
                .find(target)
                .map_or_default(|target| target.name),
            question,
            outcome: Outcome::Working,
            going: None,
        });
        self.ask_again(&id);
    }

    pub(super) fn ask_again(&mut self, id: &str) {
        let Some(ask) = self.asks.find(id) else {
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

    fn begin_asking(&mut self, target: &str) -> Result<Going> {
        let offered = self.asks.targets().iter().any(|known| known.id == target);
        offered.ok_or(Error::NotFound)?;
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
        })
    }

    /// Takes on every question that waits for a connection, if there is one now.
    pub(in crate::runtime) fn tend_asks(&mut self) {
        let now = Instant::now();
        let waits = |ask: &Ask| match ask.going.as_ref()?.step {
            Step::Waits { from, given } if from <= now => Some((ask.question.id.clone(), given)),
            _ => None,
        };
        let due = self.asks.open.iter().filter_map(waits);
        for (id, given) in due.collect::<Vec<_>>() {
            if let Err(error) = self.go_on_asking(&id, given, now) {
                self.ask_ended(&id, failed(&error.text()));
            }
        }
    }

    fn go_on_asking(&mut self, id: &str, given: bool, now: Instant) -> Result<()> {
        let Some(ask) = self.asks.find(id) else {
            return Ok(());
        };
        let (question, name) = (ask.question.clone(), ask.name.clone());
        let Some(going) = &ask.going else {
            return Ok(());
        };
        let (message, until) = (going.message.clone(), going.until);
        let late = || {
            Error::Text(text!(
                "Kodosi could not reach {name}. Try again.",
                name = name
            ))
        };
        let step = match going.to.clone() {
            To::Session {
                id: session,
                run,
                agent,
            } => {
                self.check_incarnation(session, run)?;
                let opening = self.job_capacity().and_then(|()| self.open_chat(session));
                match opening {
                    Ok(opening) => {
                        let (id, asked) = (id.to_owned(), message.clone());
                        let talk = converse(opening, question, message, agent, given);
                        self.spawn_for_person(talk, move |runtime, heard| {
                            runtime.ask_heard(&id, &asked, heard);
                        });
                        Some(Step::Runs)
                    }
                    Err(_) if given => Some(Step::Waits {
                        from: now + retry_wait(1),
                        given,
                    }),
                    Err(_) => (now < until)
                        .then_some(())
                        .ok_or_else(late)
                        .map(|()| None)?,
                }
            }
            To::Dosi(computer) => match question.ink {
                None => Some(self.dosi_asked(&question.text, Vec::new(), computer)?),
                Some(ink) => {
                    let device = computer.as_ref().map(|computer| computer.device.as_str());
                    let files = self.job_capacity().and_then(|()| self.dosi_files(device));
                    match files {
                        Ok((_, keep)) => {
                            let id = id.to_owned();
                            let keeping =
                                async move { keep_all(keep, attached(Some(ink)).await?).await };
                            self.spawn_for_person(keeping, move |runtime, files| {
                                runtime.dosi_drawing_ready(&id, &message, files);
                            });
                            Some(Step::Runs)
                        }
                        Err(_) if now < until => None,
                        Err(error) => return Err(error),
                    }
                }
            },
        };
        if let Some(step) = step
            && let Some(going) = self.asks.find(id).and_then(|ask| ask.going.as_mut())
        {
            going.step = step;
        }
        self.dosi_took(id);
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
        let asked = files.and_then(|files| self.dosi_asked(&text, files, computer));
        match asked {
            Ok(step) => {
                if let Some(going) = self.asks.going(id, message) {
                    going.step = step;
                }
                self.dosi_took(id);
            }
            Err(error) => self.ask_ended(id, failed(&error.text())),
        }
    }

    /// Dosi has the words. A question that waits for no answer is over with that.
    fn dosi_took(&mut self, id: &str) {
        let taken = self.asks.find(id).is_some_and(|ask| {
            let turn = |going: &Going| matches!(going.step, Step::Turn(_));
            !ask.question.waits && ask.going.as_ref().is_some_and(turn)
        });
        if taken {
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
            Heard::Failed(error) => self.ask_ended(id, failed(&error.text())),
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

    /// What the agent showed on its canvas since it was asked, a drawing before a picture.
    fn drawn_for(&mut self, id: &str) -> Option<Artwork> {
        let pictures = self.pictures().into_iter();
        let going = self.asks.find(id)?.going.as_ref()?;
        pictures
            .filter(|picture| Some(picture.session) == going.canvas)
            .map(|picture| picture.artwork)
            .filter(|artwork| !going.before.contains(&artwork.id))
            .min_by_key(|artwork| !artwork.name.to_ascii_lowercase().ends_with(".ink.svg"))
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

/// The session of a chat, unless it is that of Dosi.
fn session_of(target: &str) -> Option<&str> {
    let (session, _) = target.split_once(':')?;
    Some(session)
}

fn failed(why: &Text) -> Outcome {
    Outcome::Failed {
        why: why.to_string(),
    }
}
