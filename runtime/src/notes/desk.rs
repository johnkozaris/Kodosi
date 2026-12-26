//! The thread that owns the pages of an open notebook. Everything else gives it jobs.

use std::{
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use notes::{Answer, Notes};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};

use super::Place;
use crate::diagnostics::Repeats;

#[cfg(not(test))]
const QUIET: Duration = Duration::from_millis(1500);
#[cfg(test)]
const QUIET: Duration = Duration::from_millis(25);
const SYNC_WITHIN: Duration = Duration::from_secs(10);

/// What a notebook says to the views. An answer of a notebook that closed has an old number.
pub(super) struct Said {
    pub(super) generation: u64,
    pub(super) answer: Answer,
}

#[derive(Clone)]
pub(super) struct Voice {
    pub(super) saying: mpsc::Sender<Said>,
    pub(super) generation: u64,
}

impl Voice {
    pub(super) fn say(&self, frames: Vec<String>) {
        self.answer(Answer {
            frames,
            ..Answer::default()
        });
    }

    pub(super) fn answer(&self, answer: Answer) {
        if !answer.frames.is_empty() || answer.outside.is_some() {
            let said = Said {
                generation: self.generation,
                answer,
            };
            drop(self.saying.blocking_send(said));
        }
    }
}

/// What the sync has to do next.
#[derive(Default)]
pub(super) struct Asked {
    pub(super) edits: Option<EditWindow>,
    pub(super) hurry: bool,
    pub(super) noticed: bool,
    pub(super) read: bool,
    pub(super) newest: u64,
}

#[derive(Clone, Copy)]
pub(super) struct EditWindow {
    by: Instant,
    pub(super) due: Instant,
}

impl Asked {
    pub(super) fn edited(&mut self, now: Instant) {
        let by = self
            .edits
            .map_or_else(|| now + SYNC_WITHIN, |edits| edits.by);
        self.edits = Some(EditWindow {
            by,
            due: (now + QUIET).min(by),
        });
    }
}

type Job = Box<dyn FnOnce(&mut Notes) + Send>;

pub(super) struct Desk {
    jobs: mpsc::UnboundedSender<Job>,
    asked: Mutex<Asked>,
    pub(super) news: Notify,
    pub(super) voice: Voice,
    unkept: Mutex<Repeats>,
}

impl Desk {
    pub(super) fn open(
        place: Place,
        voice: Voice,
        unopened: Arc<Mutex<Repeats>>,
    ) -> io::Result<(Self, oneshot::Receiver<()>)> {
        let (jobs, mut work) = mpsc::unbounded_channel::<Job>();
        let (alive, ended) = oneshot::channel::<()>();
        let said = voice.clone();
        std::thread::Builder::new()
            .name("notes".to_owned())
            .spawn(move || {
                let _alive = alive;
                let mut place = place;
                if let Some(before) = place.before.take() {
                    drop(before.blocking_recv());
                }
                let opened = place.settle().and_then(|folder| Notes::open(&folder));
                let mut failures = unopened.lock().unwrap_or_else(PoisonError::into_inner);
                let mut notes = match opened {
                    Ok(notes) => notes,
                    Err(error) => {
                        if failures.new_failure(&error) {
                            tracing::warn!(%error, "the notes did not open");
                        }
                        return;
                    }
                };
                failures.worked();
                drop(failures);
                let unreadable = notes.unreadable();
                if unreadable > 0 {
                    tracing::warn!(
                        unreadable,
                        "some note files could not be read and stay on the disk"
                    );
                }
                while let Some(job) = work.blocking_recv() {
                    job(&mut notes);
                    said.say(notes.sync());
                }
            })?;
        let desk = Self {
            jobs,
            asked: Mutex::default(),
            news: Notify::new(),
            voice,
            unkept: Mutex::new(Repeats::new()),
        };
        Ok((desk, ended))
    }

    pub(super) fn closed(&self) -> bool {
        self.jobs.is_closed()
    }

    pub(super) fn unkept(&self) -> MutexGuard<'_, Repeats> {
        self.unkept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn give(&self, job: impl FnOnce(&mut Notes) + Send + 'static) {
        drop(self.jobs.send(Box::new(job)));
    }

    pub(super) async fn work<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut Notes) -> io::Result<T> + Send + 'static,
    ) -> io::Result<T> {
        let (done, result) = oneshot::channel();
        self.give(move |notes| drop(done.send(job(notes))));
        result
            .await
            .map_err(|_| io::Error::other("the notes closed"))?
    }

    pub(super) fn ask(&self, change: impl FnOnce(&mut Asked)) {
        change(&mut self.asked.lock().unwrap_or_else(PoisonError::into_inner));
        self.news.notify_one();
    }

    pub(super) fn asked(&self) -> Asked {
        let mut pending = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let mut asked = std::mem::take(&mut *pending);
        if asked.hurry
            && let Some(edits) = &mut asked.edits
        {
            edits.by = Instant::now();
            edits.due = edits.by;
        }
        pending.edits = asked.edits;
        asked
    }

    pub(super) fn writing_at(&self, offered: Instant) -> bool {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        if !asked.hurry && asked.edits.is_some_and(|edits| offered < edits.due) {
            return true;
        }
        asked.edits = None;
        false
    }

    /// What somebody wrote is on the disk. The views hear of it now, and the other devices soon.
    pub(super) fn kept(&self, answer: Answer) {
        if answer.changed {
            self.unkept().worked();
            self.ask(|asked| asked.edited(Instant::now()));
        }
        self.voice.answer(answer);
    }

    /// Does a job whose news the views hear.
    pub(super) async fn tell(
        &self,
        job: impl FnOnce(&mut Notes) -> io::Result<Vec<String>> + Send + 'static,
    ) -> io::Result<()> {
        let voice = self.voice.clone();
        self.work(move |notes| {
            voice.say(job(notes)?);
            Ok(())
        })
        .await
    }
}
