//! A person's notebook on this device: it opens, saves and syncs it, and lets several windows write
//! in it.

mod desk;
mod trade;

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use notes::{Answer, Landed, Notes, Reach, Reply, ToView};
use tokio::sync::{mpsc, oneshot};
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

use self::{
    desk::{Desk, Said, Voice},
    trade::Trade,
};
use crate::{diagnostics::Repeats, network::BackendClient};

const FOLDER: &str = "notes";
const LOCAL: &str = "local";
const CURRENT: &str = "current";
/// How far this device has read the notes of a person on the server.
const HEARD: &str = "heard";
/// What the person asked agents from the notes.
const ASKS: &str = "asks";
const SAID: usize = 64;

struct Open {
    name: String,
    desk: Arc<Desk>,
    ended: oneshot::Receiver<()>,
    reach: Reach,
    trade: Option<AbortOnDropHandle<()>>,
}

pub(crate) struct Notebook {
    folder: PathBuf,
    kept: Option<String>,
    saying: mpsc::Sender<Said>,
    sayings: mpsc::Receiver<Said>,
    generation: u64,
    open: Option<Open>,
    unopened: Arc<Mutex<Repeats>>,
}

fn named(name: &str) -> bool {
    name == LOCAL || Uuid::parse_str(name).is_ok()
}

/// What only this device keeps of a notebook.
fn beside(root: &Path, notebook: &str, what: &str) -> PathBuf {
    root.join(format!("{notebook}.{what}.json"))
}

fn kept(folder: &Path) -> Option<String> {
    let current = std::fs::read_to_string(folder.join(CURRENT)).unwrap_or_default();
    if named(current.trim()) && folder.join(current.trim()).is_dir() {
        return Some(current.trim().to_owned());
    }
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let written = entry.metadata().ok().filter(std::fs::Metadata::is_dir)?;
            named(&name).then_some((written.modified().ok()?, name))
        })
        .max()
        .map(|(_, name)| name)
}

/// The folder of a notebook to open, with the one that joins it and the one that has to close first.
struct Place {
    root: PathBuf,
    name: String,
    joins: Option<String>,
    before: Option<oneshot::Receiver<()>>,
}

impl Place {
    fn settle(&self) -> io::Result<PathBuf> {
        kodosi_os::fs::create_private_dir(&self.root)?;
        let folder = self.root.join(&self.name);
        kodosi_os::fs::create_private_dir(&folder)?;
        if let Some(joins) = &self.joins
            && self.root.join(joins).is_dir()
        {
            Notes::take_in(&folder, &self.root.join(joins))?;
            for what in [HEARD, ASKS] {
                drop(std::fs::remove_file(beside(&self.root, joins, what)));
            }
        }
        kodosi_os::fs::write_private(&self.root.join(CURRENT), self.name.as_bytes())?;
        Ok(folder)
    }
}

impl Notebook {
    pub(crate) fn load(data_root: &Path, starts_own: bool) -> Self {
        let folder = data_root.join(FOLDER);
        let kept = kept(&folder).or_else(|| starts_own.then(|| LOCAL.to_owned()));
        let (saying, sayings) = mpsc::channel(SAID);
        Self {
            folder,
            kept,
            saying,
            sayings,
            // A page of an app can outlive this run, so no number comes again for another notebook.
            generation: crate::clock::now_ms(),
            open: None,
            unopened: Arc::new(Mutex::new(Repeats::new())),
        }
    }

    pub(crate) fn follow(&mut self, account: Option<Uuid>, reach: Reach, network: &BackendClient) {
        self.open.take_if(|open| open.desk.closed());
        let syncing = account.filter(|_| matches!(reach, Reach::Synced | Reach::Offline));
        let wanted = match (syncing, account) {
            (Some(user), _) => Some(user.to_string()),
            // An account that may not sync yet writes into no other account's notebook.
            (None, Some(user))
                if self
                    .kept
                    .as_ref()
                    .is_some_and(|kept| kept != LOCAL && *kept != user.to_string()) =>
            {
                Some(user.to_string())
            }
            _ => self.kept.clone(),
        };
        if self.open.as_ref().map(|open| &open.name) != wanted.as_ref() {
            let before = self.open.take().map(|open| open.ended);
            self.generation += 1;
            if let Some(name) = wanted {
                let joins = syncing.map(|_| LOCAL.to_owned());
                self.open(name, joins, before);
            }
        }
        let Some(open) = &mut self.open else {
            return;
        };
        let syncs = syncing.filter(|user| open.name == user.to_string());
        if syncs.is_some() != open.trade.is_some() {
            open.trade = syncs.map(|user| Trade::start(network, &open.desk, &self.folder, user));
        }
        let reach = if open.name == LOCAL {
            Reach::Here
        } else {
            reach
        };
        if open.reach != reach {
            open.reach = reach;
            open.desk.give(move |notes| notes.reach(reach));
            if reach == Reach::Synced {
                open.desk.ask(|asked| asked.noticed = true);
            }
        }
    }

    pub(crate) fn orphan(&mut self, account: Option<Uuid>) -> bool {
        let Some(open) = self.open.take_if(|open| {
            open.name != LOCAL && account.is_none_or(|account| open.name == account.to_string())
        }) else {
            return false;
        };
        self.generation += 1;
        self.open(LOCAL.to_owned(), Some(open.name), Some(open.ended));
        true
    }

    fn open(&mut self, name: String, joins: Option<String>, before: Option<oneshot::Receiver<()>>) {
        let voice = Voice {
            saying: self.saying.clone(),
            generation: self.generation,
        };
        let place = Place {
            root: self.folder.clone(),
            name: name.clone(),
            joins,
            before,
        };
        match Desk::open(place, voice, Arc::clone(&self.unopened)) {
            Ok((desk, ended)) => {
                self.kept = Some(name.clone());
                self.open = Some(Open {
                    name,
                    desk: Arc::new(desk),
                    ended,
                    reach: Reach::default(),
                    trade: None,
                });
            }
            Err(error) => tracing::warn!(%error, "the notes did not open"),
        }
    }

    pub(crate) fn state(&self) -> Option<u64> {
        self.open.as_ref().map(|_| self.generation)
    }

    pub(crate) fn asks_file(&self) -> Option<PathBuf> {
        let open = self.open.as_ref()?;
        Some(beside(&self.folder, &open.name, ASKS))
    }

    pub(crate) fn frame(&self, notebook: u64, frame: &str) {
        let Some(open) = self.open.as_ref().filter(|_| notebook == self.generation) else {
            return;
        };
        let (frame, desk) = (frame.to_owned(), Arc::clone(&open.desk));
        open.desk.give(move |notes| match notes.frame(&frame) {
            Ok(answer) => desk.kept(answer),
            Err(error) => {
                if desk.unkept().new_failure(&error) {
                    tracing::warn!(%error, "the notes did not keep what a view sent");
                }
            }
        });
    }

    /// Writes what an agent answered on its page.
    pub(crate) fn answer(
        &self,
        reply: Reply,
    ) -> impl Future<Output = io::Result<Landed>> + Send + use<> {
        let desk = self.open.as_ref().map(|open| Arc::clone(&open.desk));
        async move {
            let desk = desk.ok_or_else(|| io::Error::other("the notes closed"))?;
            let own = Arc::clone(&desk);
            let writing = desk.work(move |notes| {
                let (landed, answer) = notes.answer(reply)?;
                own.kept(answer);
                Ok(landed)
            });
            writing.await
        }
    }

    /// Tells the views of a notebook something that it does not know itself.
    pub(crate) fn tell(&self, notebook: u64, news: ToView) {
        if let Some(open) = self.open.as_ref().filter(|_| notebook == self.generation) {
            let desk = Arc::clone(&open.desk);
            open.desk
                .give(move |notes| desk.voice.say(notes.tell(&[news])));
        }
    }

    pub(crate) fn project_changed(&self, sequence: Option<u64>) {
        if let Some(open) = &self.open {
            open.desk.ask(|asked| {
                asked.noticed = true;
                match sequence {
                    Some(sequence) => asked.newest = asked.newest.max(sequence),
                    None => asked.read = true,
                }
            });
        }
    }

    pub(crate) fn hurry(&self) {
        if let Some(open) = &self.open {
            open.desk.ask(|asked| asked.hurry = true);
        }
    }

    pub(crate) fn shutdown(&mut self) -> impl Future<Output = ()> + use<> {
        self.sayings.close();
        let ended = self.open.take().map(|open| open.ended);
        async move {
            if let Some(ended) = ended {
                drop(ended.await);
            }
        }
    }

    pub(crate) async fn said(&mut self) -> Answer {
        while let Some(said) = self.sayings.recv().await {
            if said.generation == self.generation {
                return said.answer;
            }
        }
        std::future::pending().await
    }
}

#[cfg(test)]
mod tests;
