//! What happens next for a question from a note: the agent gets the words, then its answer comes, and then what it
//! drew for that.

use std::time::Duration;

use base64::Engine as _;
use bytes::Bytes;
use notes::{File, Landed, Outcome, Question, Reply};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Step, chat_of, failed};
use crate::runtime::{
    Runtime,
    person::dosi::ForDosi,
    pipes::{Missed, Prompt, answer, give, let_go, linked},
};
use crate::{
    Error, Result,
    agents::{Agent, Spoken, no_answer},
    chat::FromNote,
    dosi::MAX_MESSAGE_BYTES,
    files::{Attached, SentFile, numbered, titled},
    pipe::{BASE64, PipeEnds},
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

async fn attached(pictures: Vec<String>) -> Result<Attached> {
    let reading = tokio::task::spawn_blocking(move || {
        let pictures = pictures.iter().map(|picture| match BASE64.decode(picture) {
            Ok(bytes) => Ok(Bytes::from(bytes)),
            Err(error) => Err(Error::Invalid(error.to_string())),
        });
        Attached::new(pictures.collect::<Result<_>>()?, Vec::new())
    });
    let unread = |error| Error::Other(format!("The pictures of a note were not read: {error}"));
    reading.await.map_err(unread)?
}

/// The files that go to Dosi with a question. They have the name of its note.
async fn named_files(
    note: String,
    pictures: Vec<String>,
    words: Option<String>,
) -> Result<Attached> {
    let pictures = (1..).zip(attached(pictures).await?.pictures);
    let pictures = pictures.map(|(number, picture)| SentFile {
        name: numbered(&titled(&note, picture.format.extension()), number),
        ..picture.into_file()
    });
    let words = words.map(|words| SentFile::new(words.into(), titled(&note, "md")));
    Ok(Attached {
        files: pictures.map(Ok).chain(words).collect::<Result<_>>()?,
        ..Attached::default()
    })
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
        let (step, chat) = (ask.step.clone(), chat_of(&ask.question.target));
        // The words are for this run of the session. After a start the list of sessions still has to come.
        let found = |(session, run, _)| self.check_incarnation(session, run).is_ok();
        let there = chat.is_none_or(found);
        let answers = matches!(step, Step::Answer) && (there || !self.lists_all());
        match (step, chat) {
            (step, _) if until <= now && !answers => self.ask_late(id, step),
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
            Step::LetGo => self.ask_done(id),
            Step::Drawing { text, .. } => self.write_answer(id, text, None),
            // Nobody knows whether the agent has the words, so another try goes on with them.
            Step::Words | Step::Answer | Step::Turn(_) => {
                if let Some(ask) = self.asks.find(id) {
                    ask.going = None;
                }
                self.asks_changed();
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
        let words = ask.words.clone();
        match step {
            Step::LetGo => {
                let telling = async move { let_go(&mut opening.await.ok()?, &words).await };
                self.work_for(id, telling, |runtime, id, ()| runtime.ask_done(id));
            }
            Step::Answer => {
                let opening = async move { opening.await.ok() };
                self.work_for(id, opening, Self::hear_answer);
            }
            _ => {
                let linking = async move { linked(opening, agent, until).await.ok() };
                self.work_for(id, linking, move |runtime, id, (chat, shown)| {
                    runtime.give_words(id, agent, chat, shown);
                });
            }
        }
    }

    /// Hands the words to the agent, in the conversation that its chat showed first.
    fn give_words(&mut self, id: &str, agent: Agent, mut chat: PipeEnds, shown: String) {
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        let destination = ask.conversation.get_or_insert(shown).clone();
        let (id_of_words, question) = (ask.words.clone(), ask.question.clone());
        self.asks.save();
        let giving = async move {
            let text = asked(&question);
            let attached = match attached(question.pictures).await {
                Ok(attached) => attached,
                Err(error) => return Some(Err(error.text())),
            };
            let prompt = Prompt {
                id: id_of_words,
                destination,
                agent,
                text,
                attached,
                waits: true,
            };
            match give(&mut chat, &prompt).await {
                Ok(()) => Some(Ok(chat)),
                Err(Missed::Refused(why)) => Some(Err(why)),
                Err(Missed::Unsent | Missed::Unconfirmed) => None,
            }
        };
        self.work_for(id, giving, |runtime, id, given| match given {
            Ok(chat) => {
                runtime.words_arrived(id, Step::Answer);
                runtime.hear_answer(id, chat);
            }
            Err(why) => runtime.ask_over(id, failed(&why)),
        });
    }

    fn words_arrived(&mut self, id: &str, step: Step) {
        if let Some(ask) = self.asks.find(id) {
            ask.step = step;
        }
        self.asks.save();
    }

    /// The agent answers over this connection or over a later one.
    fn hear_answer(&mut self, id: &str, mut chat: PipeEnds) {
        let Some(ask) = self.asks.find(id) else {
            return;
        };
        let words = ask.words.clone();
        let hearing = async move { answer(&mut chat, &words).await };
        self.work_for(id, hearing, |runtime, id, (said, shown)| {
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
        let mut question = ask.question.clone();
        // A message to Dosi has no room for more. Longer words go along as a file, as the pictures do.
        let long = asked(&question).len() > MAX_MESSAGE_BYTES;
        let words = long.then(|| std::mem::take(&mut question.words));
        let message = ForDosi {
            text: asked(&question),
            context: None,
            device,
            drafted: false,
        };
        if question.pictures.is_empty() && words.is_none() {
            let turn = self.send_to_dosi(&message, None);
            return self.dosi_asked(id, turn);
        }
        let files = named_files(question.note, question.pictures, words);
        // Without a connection it goes on waiting.
        let Ok(bringing) = self.bring_to_dosi(message.device.as_deref(), files) else {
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
        match turn {
            Ok(turn) => self.words_arrived(id, Step::Turn(turn)),
            Err(error) => self.ask_over(id, failed(&error.text())),
        }
    }

    /// Something in the conversation with Dosi changed, so an answer can be there.
    pub(in crate::runtime) fn hear_dosi(&mut self) {
        let going = self.asks.open.iter().filter(|ask| ask.going.is_some());
        let turns = going.filter_map(|ask| {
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
            runtime.asks_changed();
        });
        self.asks_changed();
    }
}

#[cfg(all(test, feature = "host"))]
mod tests {
    use serde_json::json;

    use crate::{
        canvas::{CanvasAnswer, CanvasRequest},
        runtime::{
            person::notes::asks::{Ask, Going},
            tests::{complete_next_job, registry_fixture},
        },
    };

    const SKETCH: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="260" viewBox="0 0 1000 260" fill="none" stroke-linecap="round" stroke-linejoin="round">
<path d="M10 10L20 20" stroke="#282523" stroke-width="1.5"/>
</svg>"##;

    /// The page that asked is closed, and Dosi drew something for the answer on the canvas of this computer.
    #[tokio::test]
    async fn an_answer_lands_on_its_note_with_the_drawing_that_came_with_it() {
        let (mut runtime, root) = registry_fixture();
        runtime.dosi.turn_on(true).unwrap();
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
            "text":"What is this?","note":"Whales","words":"It sings.","sketch":true,"pictures":[]});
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
}
