//! What happens next for a question from a note: the agent gets the words, then its answer comes, and then what it
//! drew for that.

use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use notes::{Outcome, Question};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Step, To, answered, failed};
use crate::runtime::{
    Runtime,
    person::dosi::keep_all,
    pipes::{Missed, Prompt, answer, give, retry_wait},
};
use crate::{
    Error, Result,
    agents::{Agent, Spoken},
    dosi::{DosiAttachment, DosiComputer},
    files::Attached,
    pipe::{BASE64, PipeEnds},
    terminal,
    text::Text,
};

/// How long the canvas of an agent has to come after an answer for which it showed something.
const CANVAS_WAIT: Duration = Duration::from_secs(10);

/// How a connection to a chat ended.
enum Heard {
    /// The next one goes on with this step.
    Lost(Step),
    Failed(Text),
    Sent,
    Answered(Spoken, Vec<String>),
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
        return Heard::Lost(if given { Step::Hear } else { Step::Give });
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
            waits: question.waits,
        };
        match give(&mut chat, &prompt).await {
            Ok(()) if question.waits => {}
            Ok(()) => return Heard::Sent,
            Err(Missed::Refused(why)) => return Heard::Failed(why),
            Err(Missed::Unsent | Missed::Unconfirmed) => return Heard::Lost(Step::Give),
        }
    }
    let answer = answer(&mut chat, &message).await;
    answer.map_or(Heard::Lost(Step::Hear), |(said, shown)| {
        Heard::Answered(said, shown)
    })
}

impl Runtime {
    /// Takes on every question that something can be done for now.
    pub(in crate::runtime) fn tend_asks(&mut self) {
        let now = Instant::now();
        let due = self.asks.open.iter().filter(|ask| {
            let going = ask.going.as_ref();
            going.is_some_and(|going| {
                going.from <= now && !matches!(going.step, Step::Turn(_) | Step::Works { .. })
            })
        });
        for id in due.map(|ask| ask.question.id.clone()).collect::<Vec<_>>() {
            if let Err(error) = self.go_on_asking(&id, now) {
                self.ask_ended(&id, failed(&error.text()));
            }
        }
    }

    fn go_on_asking(&mut self, id: &str, now: Instant) -> Result<()> {
        let Some(going) = self.asks.going(id) else {
            return Ok(());
        };
        let late = going.until <= now;
        let given = match &going.step {
            Step::Give if late => {
                self.out_of_reach(id);
                return Ok(());
            }
            Step::Give => false,
            Step::Hear => true,
            Step::Bring { text, keys } => {
                let (text, keys) = (text.clone(), keys.clone());
                self.bring_shown(id, text, keys, late);
                return Ok(());
            }
            Step::Turn(_) | Step::Works { .. } => return Ok(()),
        };
        let to = going.to.clone();
        if let To::Session { id, run, .. } = to {
            self.check_incarnation(id, run)?;
        }
        self.canvas_for(id)?;
        match to {
            To::Session {
                id: session, agent, ..
            } => {
                let opening = self.job_capacity().and_then(|()| self.open_chat(session));
                // Without a connection it goes on waiting.
                if let (Ok(opening), Some(ask)) = (opening, self.asks.find(id)) {
                    let name = || Uuid::now_v7().to_string();
                    let message = ask.message.get_or_insert_with(name).clone();
                    let question = ask.question.clone();
                    let talk = converse(opening, question, message, agent, given);
                    self.work_for(id, talk, Self::ask_heard);
                }
                Ok(())
            }
            To::Dosi(computer) => self.ask_dosi(id, computer),
        }
    }

    /// Where the agent shows what it draws. That stays connected from now on, so its chat can be reached too.
    fn canvas_for(&mut self, id: &str) -> Result<Option<Uuid>> {
        let Some(going) = self.asks.going(id).filter(|going| going.canvas.is_none()) else {
            return Ok(self.asks.going(id).and_then(|going| going.canvas));
        };
        let (to, client) = (going.to.clone(), going.lease.0.clone());
        let canvas = match to {
            To::Session { id, .. } => Some(id),
            To::Dosi(computer) => {
                let device = computer.as_ref().map(|computer| computer.device.as_str());
                self.dosi_canvas_of(device)
            }
        };
        if let Some(canvas) = canvas {
            self.keep_connected(canvas, &client)?;
        }
        if let Some(going) = self.asks.going(id) {
            going.canvas = canvas;
        }
        Ok(canvas)
    }

    /// Runs something for a question. What comes of it counts only while the question still waits for it.
    fn work_for<T: Send + 'static>(
        &mut self,
        id: &str,
        work: impl Future<Output = T> + Send + 'static,
        after: impl FnOnce(&mut Self, &str, T) + Send + 'static,
    ) {
        self.asks.works += 1;
        let number = self.asks.works;
        let ended = CancellationToken::new();
        if let Some(going) = self.asks.going(id) {
            let _ends = ended.clone().drop_guard();
            going.step = Step::Works { number, _ends };
        }
        let id = id.to_owned();
        let work = async move { ended.run_until_cancelled(work).await };
        self.spawn_for_person(work, move |runtime, done| {
            let step = runtime.asks.going(&id).map(|going| &going.step);
            let waits = matches!(step, Some(Step::Works { number: now, .. }) if *now == number);
            if let Some(done) = done.filter(|_| waits) {
                after(runtime, &id, done);
            }
        });
    }

    fn ask_dosi(&mut self, id: &str, computer: Option<DosiComputer>) -> Result<()> {
        let Some(question) = self.asks.find(id).map(|ask| &ask.question) else {
            return Ok(());
        };
        let Some(ink) = question.ink.clone() else {
            let text = question.text.clone();
            return self.dosi_asked(id, &text, Vec::new(), computer);
        };
        let device = computer.as_ref().map(|computer| computer.device.as_str());
        let files = self.job_capacity().and_then(|()| self.dosi_files(device));
        // Without a connection it goes on waiting.
        if let Ok((_, keep)) = files {
            let keeping = async move { keep_all(keep, attached(Some(ink)).await?).await };
            self.work_for(id, keeping, move |runtime, id, files| {
                runtime.dosi_has_ink(id, files, computer);
            });
        }
        Ok(())
    }

    fn dosi_has_ink(
        &mut self,
        id: &str,
        files: Result<Vec<DosiAttachment>>,
        computer: Option<DosiComputer>,
    ) {
        let text = self.asks.find(id).map(|ask| ask.question.text.clone());
        let asked = match (files, text) {
            (Ok(files), Some(text)) => self.dosi_asked(id, &text, files, computer),
            (Err(error @ (Error::Refused(_) | Error::Invalid(_))), _) => Err(error),
            // Dosi has no words yet, so they go out with the next connection.
            _ => {
                self.try_again(id, Step::Give);
                Ok(())
            }
        };
        if let Err(error) = asked {
            self.ask_ended(id, failed(&error.text()));
        }
    }

    /// Dosi has the words. A question that waits for no answer is over with that.
    fn dosi_asked(
        &mut self,
        id: &str,
        text: &str,
        files: Vec<DosiAttachment>,
        computer: Option<DosiComputer>,
    ) -> Result<()> {
        let turn = self.dosi.send(text, files, None, computer, None)?;
        if let Some(going) = self.asks.going(id) {
            going.step = Step::Turn(turn);
        }
        if self.asks.find(id).is_some_and(|ask| !ask.question.waits) {
            self.ask_ended(id, Outcome::Sent);
        }
        Ok(())
    }

    /// Something in the conversation with Dosi changed, so an answer can be there.
    pub(in crate::runtime) fn hear_dosi(&mut self) {
        let turns = self.asks.open.iter().filter_map(|ask| {
            let Step::Turn(turn) = &ask.going.as_ref()?.step else {
                return None;
            };
            Some((ask.question.id.clone(), self.dosi.said_in(turn)?))
        });
        for (id, (said, shown)) in turns.collect::<Vec<_>>() {
            self.ask_answered(&id, said, shown);
        }
    }

    fn ask_heard(&mut self, id: &str, heard: Heard) {
        match heard {
            Heard::Lost(step) => self.try_again(id, step),
            Heard::Failed(why) => self.ask_ended(id, failed(&why)),
            Heard::Sent => self.ask_ended(id, Outcome::Sent),
            Heard::Answered(said, shown) => self.ask_answered(id, said, shown),
        }
    }

    fn try_again(&mut self, id: &str, step: Step) {
        if let Some(going) = self.asks.going(id) {
            going.failures += 1;
            going.from = Instant::now() + retry_wait(going.failures);
            going.step = step;
        }
    }

    fn ask_answered(&mut self, id: &str, said: Spoken, keys: Vec<String>) {
        let text = match said {
            Ok(text) => text,
            Err(why) => return self.ask_ended(id, failed(&why)),
        };
        if keys.is_empty() {
            self.ask_ended(id, answered(text, None));
        } else if let Some(going) = self.asks.going(id) {
            going.go_on(Step::Bring { text, keys }, CANVAS_WAIT);
        }
    }

    /// Takes in what the agent showed for its answer, once its canvas is in reach. Files that a note cannot take
    /// stay there.
    fn bring_shown(&mut self, id: &str, text: String, keys: Vec<String>, late: bool) {
        let canvas = self.canvas_for(id).ok().flatten();
        let there = canvas.and_then(|canvas| self.picture_of(canvas, &keys));
        if there.is_none() && !late {
            return;
        }
        let choice = there.flatten().filter(|_| !late);
        let artwork = choice.as_ref().map(|choice| choice.artwork.clone());
        let reading = choice.and_then(|choice| self.read_picture(choice));
        let (Some(artwork), Some(reading)) = (artwork, reading) else {
            return self.ask_ended(id, answered(text, None));
        };
        self.work_for(id, reading, move |runtime, id, bytes| {
            // A canvas that just came back can still show an older one.
            let Some(bytes) = bytes else {
                return runtime.try_again(id, Step::Bring { text, keys });
            };
            if let Some(ask) = runtime.asks.find(id) {
                ask.picture = Some((artwork.id.clone(), bytes));
            }
            runtime.ask_ended(id, answered(text, Some(artwork)));
        });
    }
}
