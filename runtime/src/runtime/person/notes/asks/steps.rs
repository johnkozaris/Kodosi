//! What happens next for a question from a note: the agent gets the words, then its answer comes, and then what it
//! drew for that.

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use base64::Engine as _;
use bytes::Bytes;
use notes::{File, Landed, Outcome, Question, Reply};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Step, Words, chat_of, failed};
use crate::runtime::{
    Runtime,
    person::dosi::ForDosi,
    pipes::{Missed, Prompt, answer, give, let_go, linked},
};
use crate::{
    Error, Result,
    agents::{Agent, Spoken, no_answer},
    chat::FromNote,
    files::Attached,
    pipe::{BASE64, PipeEnds},
    terminal,
    text::language,
};

/// How long the canvas of an agent has to come after an answer for which it showed something.
const CANVAS_WAIT: Duration = Duration::from_secs(10);

/// The question as an agent reads it, with the note below.
fn asked(question: &Question) -> String {
    let note = FromNote {
        name: question.note.clone(),
        text: question.words.clone(),
    };
    note.asked(&question.text, question.sketch)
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

/// Gives the agent the words over one connection to its chat, unless that has them already, and hears its answer.
/// Nothing comes when the connection went.
async fn converse(
    opening: terminal::Answer<PipeEnds>,
    mut question: Question,
    words: Arc<Words>,
    agent: Agent,
    until: Instant,
) -> Option<(Spoken, Vec<String>)> {
    let refused = |why| Some((Err(why), Vec::new()));
    if words.arrived.load(Ordering::Acquire) {
        return answer(&mut opening.await.ok()?, &words.name).await;
    }
    let (mut chat, shown) = linked(opening, agent, until).await.ok()?;
    let attached = match attached(question.ink.take()).await {
        Ok(attached) => attached,
        Err(error) => return refused(error.text()),
    };
    let destination = words.conversation.get_or_init(|| Some(shown)).clone()?;
    let prompt = Prompt {
        id: words.name.clone(),
        destination,
        agent,
        text: asked(&question),
        attached,
        waits: true,
    };
    match give(&mut chat, &prompt).await {
        Ok(()) => words.arrived.store(true, Ordering::Release),
        Err(Missed::Refused(why)) => return refused(why),
        Err(Missed::Unsent | Missed::Unconfirmed) => return None,
    }
    answer(&mut chat, &words.name).await
}

impl Runtime {
    /// Takes on every question that something can be done for now.
    pub(in crate::runtime) fn tend_asks(&mut self) {
        let now = Instant::now();
        let due = self.asks.open.iter().filter(|ask| ask.is_due(now));
        for id in due.map(|ask| ask.question.id.clone()).collect::<Vec<_>>() {
            self.go_on_asking(&id, now);
        }
    }

    fn go_on_asking(&mut self, id: &str, now: Instant) {
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        let Some(until) = ask.going.as_ref().map(|going| going.until) else {
            return;
        };
        let (step, hears, chat) = (ask.step.clone(), ask.hears(), chat_of(&ask.question.target));
        // The words are for this run of the session.
        let found = |(session, run, _)| self.check_incarnation(session, run).is_ok();
        let there = chat.is_none_or(found);
        match (step, chat) {
            (step, _) if until <= now && !(hears && there) => self.ask_late(id, step),
            (Step::Drawing { text, keys }, _) => self.bring_drawing(id, text, &keys),
            (_, None) => self.ask_dosi(id),
            (step, Some((session, _, agent))) if there => {
                self.ask_chat(id, session, agent, &step, until);
            }
            // It waits until its session is there again.
            _ => {}
        }
    }

    /// The time of a question is over.
    fn ask_late(&mut self, id: &str, step: Step) {
        match step {
            Step::LetGo => drop(self.asks.take(id)),
            Step::Drawing { text, .. } => self.write_answer(id, text, None),
            // Nobody knows whether the agent has the words, so another try goes on with them.
            Step::Answer | Step::Turn(_) => {
                let name = self.asks.find(id).map_or_default(|ask| ask.name.clone());
                let why = text!("Kodosi could not reach {name}. Try again.", name = name);
                self.stop_asking(id, failed(&why));
            }
        }
    }

    fn ask_chat(&mut self, id: &str, session: Uuid, agent: Agent, step: &Step, until: Instant) {
        // Its canvas and its chat are in reach over the same connection. Without one it goes on waiting.
        let opening = self.canvas_for(id).ok_or(Error::NotFound);
        let opening = opening.and_then(|_| self.job_capacity());
        let opening = opening.and_then(|()| self.open_chat(session));
        let (Ok(opening), Some(ask)) = (opening, self.asks.find(id)) else {
            return;
        };
        let words = Arc::clone(&ask.words);
        if matches!(step, Step::LetGo) {
            let telling = async move { let_go(&mut opening.await.ok()?, &words.name).await };
            return self.work_for(id, telling, |runtime, id, ()| drop(runtime.asks.take(id)));
        }
        let talk = converse(opening, ask.question.clone(), words, agent, until);
        self.work_for(id, talk, |runtime, id, (said, shown)| {
            runtime.ask_answered(id, said, shown);
        });
    }

    /// Where the agent shows what it draws. That stays connected from now on.
    fn canvas_for(&mut self, id: &str) -> Option<Uuid> {
        let ask = self.asks.find(id)?;
        let client = ask.going.as_ref()?.lease.0.clone();
        let session = chat_of(&ask.question.target).map(|(session, ..)| session);
        let canvas = session.or_else(|| self.dosi_canvas_of(self.dosi_device().as_deref()))?;
        self.keep_connected(canvas, &client).ok()?;
        Some(canvas)
    }

    /// Runs something for a question, and tries again when nothing comes of it. It counts only while the question
    /// still waits for it.
    fn work_for<T: Send + 'static>(
        &mut self,
        id: &str,
        work: impl Future<Output = Option<T>> + Send + 'static,
        after: impl FnOnce(&mut Self, &str, T) + Send + 'static,
    ) {
        let Some(going) = self.asks.going(id) else {
            return;
        };
        let ended = CancellationToken::new();
        going.work = Some(ended.clone().drop_guard());
        let id = id.to_owned();
        let work = ended.clone().run_until_cancelled_owned(work);
        self.spawn_for_person(work, move |runtime, done| {
            let Some(going) = runtime.asks.going(&id).filter(|_| !ended.is_cancelled()) else {
                return;
            };
            going.work = None;
            match done.flatten() {
                Some(done) => after(runtime, &id, done),
                None => going.try_again(),
            }
        });
    }

    fn ask_dosi(&mut self, id: &str) {
        // The answer can come with a drawing, so the canvas has to be in reach by then.
        self.canvas_for(id);
        let device = self.dosi_device();
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        let ink = ask.question.ink.clone();
        let message = ForDosi {
            text: asked(&ask.question),
            context: None,
            device,
            drafted: false,
        };
        if ink.is_none() {
            let turn = self.send_to_dosi(&message, None);
            return self.dosi_asked(id, turn);
        }
        // Without a connection it goes on waiting.
        let Ok(bringing) = self.bring_to_dosi(message.device.as_deref(), attached(ink)) else {
            return;
        };
        let bringing = async move {
            let brought = bringing.await;
            // Dosi has no words yet, so they go out with the next connection.
            let ends = matches!(brought, Ok(_) | Err(Error::Refused(_) | Error::Invalid(_)));
            ends.then_some(brought)
        };
        self.work_for(id, bringing, move |runtime, id, brought| {
            let turn = brought.and_then(|brought| runtime.send_to_dosi(&message, Some(brought)));
            runtime.dosi_asked(id, turn);
        });
    }

    fn dosi_asked(&mut self, id: &str, turn: Result<String>) {
        match (turn, self.asks.find(id)) {
            (Ok(turn), Some(ask)) => ask.step = Step::Turn(turn),
            (Err(error), _) => self.ask_over(id, failed(&error.text())),
            _ => {}
        }
    }

    /// Something in the conversation with Dosi changed, so an answer can be there.
    pub(in crate::runtime) fn hear_dosi(&mut self) {
        // The computer that answers a phone writes into the log of the account.
        if cfg!(feature = "phone") && self.dosi_chat().book_user().is_none() {
            return;
        }
        let turns = self.asks.open.iter().filter_map(|ask| {
            let Step::Turn(turn) = &ask.step else {
                return None;
            };
            Some((ask.question.id.clone(), self.dosi.said_in(turn)?))
        });
        for (id, (said, shown)) in turns.collect::<Vec<_>>() {
            self.ask_answered(&id, said, shown);
        }
    }

    fn ask_answered(&mut self, id: &str, said: Spoken, keys: Vec<String>) {
        match (said, self.asks.find(id)) {
            (Err(why), _) => self.ask_over(id, failed(&why)),
            (Ok(text), Some(ask)) if !keys.is_empty() => {
                ask.step = Step::Drawing { text, keys };
                if let Some(going) = &mut ask.going {
                    going.go_on(CANVAS_WAIT);
                }
            }
            (Ok(text), _) => self.write_answer(id, text, None),
        }
    }

    /// Takes in what the agent showed for its answer, once its canvas is in reach. What a note cannot take stays
    /// there.
    fn bring_drawing(&mut self, id: &str, text: String, keys: &[String]) {
        let canvas = self.canvas_for(id);
        let Some(choice) = canvas.and_then(|canvas| self.picture_of(canvas, keys)) else {
            return;
        };
        // A canvas that just came back can still show an older one.
        let Some(reading) = choice.and_then(|choice| self.read_picture(choice)) else {
            return self.write_answer(id, text, None);
        };
        self.work_for(id, reading, |runtime, id, file| {
            runtime.write_answer(id, text, Some(file));
        });
    }

    /// Writes the answer on the page that asked. The question is over with that, so nothing brings it twice.
    fn write_answer(&mut self, id: &str, words: String, shown: Option<File>) {
        if words.is_empty() && shown.is_none() {
            return self.ask_over(id, failed(&no_answer()));
        }
        let Some(mut ask) = self.asks.take(id) else {
            return;
        };
        let writing = self.notes.answer(Reply {
            leaf: ask.question.leaf.clone(),
            name: ask.name.clone(),
            words,
            shown,
        });
        self.spawn_for_person(writing, move |runtime, landed| {
            let name = &ask.name;
            let why = match landed {
                Ok(Landed::OnPage) => return,
                Ok(Landed::Nowhere) => text!("{name} answered, but the note is gone.", name = name),
                Ok(Landed::Full) => text!(
                    "{name} answered, but the note has no room for it.",
                    name = name
                ),
                Err(error) => Error::from(error).text(),
            };
            let why = why.in_language(language());
            (ask.going, ask.outcome) = (None, Outcome::InChat { why });
            runtime.asks.open.push(ask);
            runtime.tell_asks();
        });
        self.tell_asks();
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;
    use crate::{
        network::WAY,
        runtime::{person::notes::asks::Ask, tests::registry_fixture},
    };

    /// The page that asked is closed, and Dosi drew something for the answer on the canvas of this computer.
    #[cfg(feature = "host")]
    #[tokio::test]
    async fn an_answer_lands_on_its_note_with_the_drawing_that_came_with_it() {
        use crate::{
            canvas::{CanvasAnswer, CanvasRequest},
            runtime::{person::notes::asks::Going, tests::complete_next_job},
        };

        const SKETCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="260" viewBox="0 0 1000 260" fill="none" stroke-linecap="round" stroke-linejoin="round">
<path d="M10 10L20 20" stroke="#282523" stroke-width="1.5"/>
</svg>"##;

        let (mut runtime, root) = registry_fixture();
        runtime.notes_account();
        runtime.keep_dosi_canvas();
        let sketch = root.path().join("whale.ink.svg");
        std::fs::write(&sketch, SKETCH).unwrap();
        let canvas = runtime.dosi_canvas_of(None).unwrap();
        let link = sketch.to_str().unwrap().to_owned();
        let board = runtime.canvas_target(canvas).unwrap();
        let shown = board.ask(CanvasRequest::Show { link }).await.unwrap();
        let CanvasAnswer::Shown { key } = shown else {
            panic!("{shown:?}");
        };
        while runtime.pictures().is_empty() {
            tokio::task::yield_now().await;
        }

        let question = json!({"view":"v","id":"whale","leaf":"day:2026-11-28","target":"dosi",
            "text":"What is this?","note":"Whales","words":"It sings.","sketch":true});
        let mut ask = Ask::new(serde_json::from_value(question).unwrap());
        ask.going = Some(Going::begin());
        runtime.asks.open.push(ask);
        runtime.ask_answered("whale", Ok("A whale.".to_owned()), vec![key]);
        while !runtime.asks.open.is_empty() || runtime.jobs.len() > 0 {
            runtime.tend_asks();
            complete_next_job(&mut runtime).await;
        }

        let open = json!({"type":"open","view":"v","today":"2026-11-28"});
        runtime.notes_send(runtime.notes.state().unwrap(), &open.to_string());
        let book = &runtime.notes.said().await.frames[0];
        let book = serde_json::from_str::<serde_json::Value>(book).unwrap();
        let page = &book["leaves"][0]["body"];
        let text = page["text"].as_str().unwrap();
        let id = text.strip_circumfix("> A whale.\n![](ink:", ")\n").unwrap();
        assert_eq!(page["ink"][id]["sketch"][0]["d"], "M10 10L20 20");
        runtime.stop(false).await;
    }

    /// The picture of a question can be ready in the moment in which the person puts the question away.
    #[tokio::test]
    async fn words_that_the_person_took_back_first_do_not_go_out() {
        let (mut runtime, _root) = registry_fixture();
        let question = json!({"view":"v","id":"whale","leaf":"whale","target":"studio",
            "text":"What is this?","note":"Whales","words":"It sings.","sketch":false});
        let ask = Ask::new(serde_json::from_value(question).unwrap());
        let (question, words) = (ask.question.clone(), Arc::clone(&ask.words));
        runtime.let_go(ask);

        let (chat, receiver) = mpsc::channel(1);
        let shown = json!({"snapshot":{"destination":"first","facts":{"agent":"copilot"}}});
        chat.send(serde_json::to_vec(&shown).unwrap())
            .await
            .unwrap();
        drop(chat);
        let (sender, mut heard) = mpsc::channel(1);
        let opening = Box::pin(async { Ok(PipeEnds { sender, receiver }) });
        let until = Instant::now() + WAY;
        let said = converse(opening, question, words, Agent::Copilot, until).await;
        assert!(said.is_none());
        assert_eq!(heard.recv().await, None, "the chat hears nothing");
    }
}
