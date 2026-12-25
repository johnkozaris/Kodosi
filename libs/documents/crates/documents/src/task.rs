use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use document::{ClosedReason, Effect, Hash, Input, Live, PipeId, Rev, Viewer};
use tokio::{
    sync::{mpsc, oneshot},
    time::Instant,
};

use crate::{
    OpenError, Worker,
    disk::{self, Stamp, hash_of},
    formats::Opener,
    journal::{Found, Journal},
    memory::{self, Memory, Remembered},
    watch::{State, Watch},
};

const SAVE_AFTER_LAST: Duration = Duration::from_secs(2);
const SAVE_AFTER_FIRST: Duration = Duration::from_secs(15);
const CLOSE_AFTER: Duration = Duration::from_mins(1);
const RETRY_SAVE: Duration = Duration::from_secs(1);
const MOST_WAITING: usize = 8 * 1024 * 1024;
const COMMANDS: usize = 256;
const BATCH: usize = 64;
const OUTSIDE: &str = "Another program";

pub(crate) enum Command {
    Connect {
        pipe: PipeId,
        viewer: Viewer,
        outgoing: Outgoing,
        accepted: oneshot::Sender<()>,
    },
    Input(Input),
    Close(ClosedReason),
}

pub(crate) struct Outgoing {
    frames: mpsc::Sender<Arc<[u8]>>,
    pub(crate) waiting: Arc<AtomicUsize>,
}

impl Outgoing {
    pub(crate) fn channel() -> (Self, mpsc::Receiver<Arc<[u8]>>) {
        let (frames, incoming) = mpsc::channel(COMMANDS);
        (
            Self {
                frames,
                waiting: Arc::default(),
            },
            incoming,
        )
    }

    fn send(&self, frame: &Arc<[u8]>, catchup: bool) -> bool {
        let permit = match self.frames.try_reserve() {
            Ok(permit) => permit,
            // A dropped writer has already queued Left behind its edits.
            Err(mpsc::error::TrySendError::Closed(())) => return true,
            Err(mpsc::error::TrySendError::Full(())) => return false,
        };
        // A single snapshot may exceed the normal backlog. Repeated joins
        // and asset requests must still be bounded for a stalled reader.
        let limit = if catchup {
            document::MOST_HISTORY_BYTES as usize
        } else {
            MOST_WAITING
        };
        if self.waiting.load(Ordering::Relaxed) > limit {
            return false;
        }
        self.waiting.fetch_add(frame.len(), Ordering::Relaxed);
        permit.send(Arc::clone(frame));
        true
    }
}

fn new_epoch() -> io::Result<u64> {
    Ok(getrandom::u64()? >> 16)
}

pub(crate) fn start(
    path: PathBuf,
    folder: PathBuf,
    format: Arc<dyn Opener>,
    memory: Arc<Memory>,
) -> Result<Worker, OpenError> {
    let (file, stamp) = disk::read_file(&path).map_err(|error| match error.kind() {
        io::ErrorKind::FileTooLarge => OpenError::TooLarge,
        _ => OpenError::Io(error),
    })?;
    let (document, journal, mismatched, remembered) =
        match open_or_restore(&path, &folder, &file, format.as_ref(), &memory) {
            Ok(opened) => opened,
            Err(error @ OpenError::Recovery(_)) => {
                tracing::warn!(%error, "showing the saved file read-only");
                let document = format
                    .open(file.clone(), new_epoch()?, HashMap::new())
                    .map_err(|_| error)?;
                (document, Log::Recovery, None, HashMap::new())
            }
            Err(error) => return Err(error),
        };
    let disk = match mismatched {
        Some(expected) => Disk::Expected(expected),
        None => Disk::Current(file, stamp),
    };
    let unsaved = (document.rev() != document.saved_rev()).then(Instant::now);
    let (commands, incoming) = mpsc::channel(COMMANDS);
    let task = Task {
        document,
        journal,
        path,
        folder,
        disk,
        refused: None,
        pipes: HashMap::new(),
        first_unsaved: unsaved,
        last_unsaved: unsaved,
        retry_at: None,
        close_at: Some(Instant::now() + CLOSE_AFTER),
        memory,
        remembered,
    };
    let finished = tokio::spawn(task.run(incoming));
    Ok(Worker { commands, finished })
}

fn open_or_restore(
    path: &Path,
    folder: &Path,
    disk: &[u8],
    format: &dyn Opener,
    memory: &Memory,
) -> Result<Opened, OpenError> {
    let found = Journal::find(folder, path);
    if let Ok(Some(found)) = found {
        let Found {
            original,
            restored,
            records,
            saved_hash,
            whole,
        } = found;
        let known = saved_hash.unwrap_or_else(|| hash_of(&original));
        let mismatched = (hash_of(disk) != known).then_some(known);
        let document = format
            .restore(original, restored, &records)
            .map_err(|problem| {
                OpenError::Recovery(io::Error::new(io::ErrorKind::InvalidData, problem))
            })?;
        let journal = Journal::resume(folder, whole).map_err(OpenError::Recovery)?;
        memory.forget(path)?;
        return Ok((document, Log::Active(journal), mismatched, HashMap::new()));
    }
    let remembered = memory.recall(path);
    let seqs = memory::seqs_of(&remembered);
    if let Err(error) = found {
        return Err(OpenError::Recovery(error));
    }
    let epoch = new_epoch()?;
    let document = format.open(disk.to_vec(), epoch, seqs)?;
    Ok((document, Log::Fresh(epoch), None, remembered))
}

type Opened = (
    Box<dyn Live>,
    Log,
    Option<Hash>,
    HashMap<String, Remembered>,
);

enum Log {
    Fresh(u64),
    Active(Journal),
    Recovery,
}

enum Disk {
    Current(Vec<u8>, Stamp),
    Expected(Hash),
}

impl Disk {
    fn stamp(&self) -> Option<Stamp> {
        match self {
            Self::Current(_, stamp) => Some(*stamp),
            Self::Expected(_) => None,
        }
    }

    fn file(&self) -> io::Result<&[u8]> {
        match self {
            Self::Current(file, _) => Ok(file),
            Self::Expected(_) => Err(io::Error::other(
                "the outside write has not been reconciled",
            )),
        }
    }
}

enum Work {
    Batch(Vec<Command>),
    Deadline,
    Outside,
    Removed,
    Close,
}

struct Task {
    document: Box<dyn Live>,
    journal: Log,
    path: PathBuf,
    folder: PathBuf,
    disk: Disk,
    refused: Option<(Stamp, Rev, Hash)>,
    pipes: HashMap<PipeId, Outgoing>,
    first_unsaved: Option<Instant>,
    last_unsaved: Option<Instant>,
    retry_at: Option<Instant>,
    close_at: Option<Instant>,
    memory: Arc<Memory>,
    remembered: HashMap<String, Remembered>,
}

impl Task {
    async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        let mut watch = Watch::start(&self.path).await;
        let mut work = self.inspect(&mut watch).await;
        loop {
            if let Some(current) = work {
                let processed = tokio::task::spawn_blocking(move || {
                    match self.process(current) {
                        Ok(false) => Some(self),
                        Ok(true) => None,
                        Err(problem) => {
                            // An edit must never be acknowledged without its log.
                            tracing::warn!(%problem, "the document journal failed");
                            self.close_pipes(ClosedReason::Failed);
                            None
                        }
                    }
                })
                .await;
                match processed {
                    Ok(Some(task)) => self = task,
                    Ok(None) => return,
                    Err(problem) => {
                        tracing::warn!(%problem, "the document worker stopped");
                        return;
                    }
                }
            }
            let deadline = self.next_deadline();
            work = tokio::select! {
                first = commands.recv() => Some(match first {
                    Some(command) => {
                        let mut batch = vec![command];
                        while batch.len() < BATCH {
                            let Ok(command) = commands.try_recv() else { break };
                            batch.push(command);
                        }
                        Work::Batch(batch)
                    }
                    None => Work::Close,
                }),
                () = sleep_until(deadline) => Some(Work::Deadline),
                () = watch.changed() => self.inspect(&mut watch).await,
            };
        }
    }

    async fn inspect(&mut self, watch: &mut Watch) -> Option<Work> {
        match watch.inspect(&self.path).await {
            State::Removed => Some(Work::Removed),
            State::Present(stamp)
                if !matches!(self.journal, Log::Recovery) && Some(stamp) != self.disk.stamp() =>
            {
                Some(Work::Outside)
            }
            _ => None,
        }
    }

    fn process(&mut self, work: Work) -> io::Result<bool> {
        match work {
            Work::Batch(batch) => return self.take(batch),
            Work::Deadline => {
                if self.close_at.is_some_and(|at| at <= Instant::now()) {
                    self.finish(ClosedReason::Failed)?;
                    return Ok(true);
                }
                self.retry_at = None;
                self.save()?;
            }
            Work::Outside => {
                if self.refresh()?.is_some() {
                    self.rotate_if_needed()?;
                }
            }
            Work::Removed => {
                self.close_pipes(ClosedReason::Removed);
                self.remove_clean_journal();
                return Ok(true);
            }
            Work::Close => {
                self.finish(ClosedReason::Failed)?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn take(&mut self, batch: Vec<Command>) -> io::Result<bool> {
        let mut effects = Vec::new();
        for command in batch {
            match command {
                Command::Connect {
                    pipe,
                    viewer,
                    outgoing,
                    accepted,
                } => {
                    self.close_at = None;
                    self.pipes.insert(pipe, outgoing);
                    effects.extend(self.document.step(Input::Connected {
                        pipe,
                        viewer,
                        recovery: matches!(self.journal, Log::Recovery),
                    }));
                    let _joined = accepted.send(());
                }
                Command::Input(input) => {
                    if let Input::Left { pipe } = &input {
                        self.pipes.remove(pipe);
                    }
                    let next = self.document.step(input);
                    let at_once = next.iter().any(|effect| {
                        matches!(
                            effect,
                            Effect::Send { catchup: true, .. } | Effect::Settle { .. }
                        )
                    });
                    effects.extend(next);
                    if at_once {
                        self.run_effects(std::mem::take(&mut effects))?;
                    }
                }
                Command::Close(reason) => {
                    self.run_effects(effects)?;
                    self.finish(reason)?;
                    return Ok(true);
                }
            }
        }
        self.run_effects(effects)?;
        self.rotate_if_needed()?;
        if self.document.is_empty() && self.close_at.is_none() {
            let wait = if !matches!(self.journal, Log::Recovery) {
                CLOSE_AFTER
            } else {
                Duration::ZERO
            };
            self.close_at = Some(Instant::now() + wait);
        }
        Ok(false)
    }

    fn next_deadline(&self) -> Option<Instant> {
        let saving = self
            .first_unsaved
            .zip(self.last_unsaved)
            .map(|(first, last)| (first + SAVE_AFTER_FIRST).min(last + SAVE_AFTER_LAST));
        [saving, self.retry_at, self.close_at]
            .into_iter()
            .flatten()
            .min()
    }

    fn writable_log(&mut self) -> io::Result<&mut Journal> {
        if let Log::Fresh(epoch) = self.journal {
            let journal = Journal::start(
                &self.folder,
                &self.path,
                self.disk.file()?,
                epoch,
                0,
                memory::seqs_of(&self.remembered),
                Default::default(),
            )?;
            self.journal = Log::Active(journal);
            self.memory.forget(&self.path)?;
        }
        match &mut self.journal {
            Log::Active(journal) => Ok(journal),
            _ => Err(io::Error::other("the journal is unavailable")),
        }
    }

    fn run_effects(&mut self, effects: Vec<Effect>) -> io::Result<()> {
        let mut appended = false;
        let mut sends = Vec::new();
        for effect in effects {
            match effect {
                Effect::Append(record) => {
                    self.writable_log()?.append(&record)?;
                    appended = true;
                }
                Effect::Unsaved => {
                    let now = Instant::now();
                    self.first_unsaved.get_or_insert(now);
                    self.last_unsaved = Some(now);
                }
                other => sends.push(other),
            }
        }
        if appended {
            self.writable_log()?.sync()?;
        }
        for effect in sends {
            match effect {
                Effect::Send { to, frame, catchup } => self.send(&to, &frame, catchup),
                Effect::Drop { pipe } => {
                    self.pipes.remove(&pipe);
                    let more = self.document.step(Input::Left { pipe });
                    self.send_all(more);
                }
                Effect::Settle { mine } => self.settle(mine)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn rotate_if_needed(&mut self) -> io::Result<()> {
        if self.retry_at.is_none() && self.should_rotate() {
            self.save()?;
        }
        Ok(())
    }

    fn should_rotate(&self) -> bool {
        self.disk.stamp().is_some()
            && matches!(&self.journal, Log::Active(journal)
                if self.document.needs_seal() || journal.bytes() > document::MOST_HISTORY_BYTES)
    }

    fn send_all(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            if let Effect::Send { to, frame, catchup } = effect {
                self.send(&to, &frame, catchup);
            }
        }
    }

    fn send(&mut self, to: &[PipeId], frame: &Arc<[u8]>, catchup: bool) {
        let behind = to
            .iter()
            .copied()
            .filter(|id| {
                self.pipes
                    .get(id)
                    .is_some_and(|outgoing| !outgoing.send(frame, catchup))
            })
            .collect::<Vec<_>>();
        for pipe in behind {
            self.pipes.remove(&pipe);
            let more = self.document.step(Input::Left { pipe });
            self.send_all(more);
        }
    }

    fn save(&mut self) -> io::Result<()> {
        if self.document.rev() != self.document.saved_rev() {
            let expected = match self.disk.stamp().filter(|stamp| stamp.current(&self.path)) {
                Some(stamp) => Some(stamp),
                None => self.refresh()?,
            };
            self.first_unsaved = None;
            self.last_unsaved = None;
            let writable = match expected {
                Some(expected) => self.save_changes(expected)?,
                None => true,
            };
            if self.document.rev() != self.document.saved_rev() {
                let effects = self.document.step(Input::SaveWaits);
                self.send_all(effects);
                // Only another edit can make a revision fit that the file cannot take.
                self.retry_at = writable.then(|| Instant::now() + RETRY_SAVE);
                return Ok(());
            }
        }
        if self.should_rotate() {
            self.start_new_journal()?;
        }
        Ok(())
    }

    fn save_changes(&mut self, expected: Stamp) -> io::Result<bool> {
        for effect in self.document.save(self.disk.file()?) {
            match effect {
                Effect::Write { file, .. } => {
                    if !self.put(file, expected)? {
                        return Ok(true);
                    }
                }
                Effect::Unwritable(problem) => {
                    tracing::warn!(%problem, "an edited document stays unsaved");
                    return Ok(false);
                }
                _ => {}
            }
        }
        Ok(true)
    }

    /// Puts the document in its file. Says no if the disk does not let it now.
    fn put(&mut self, file: Vec<u8>, expected: Stamp) -> io::Result<bool> {
        match disk::replace(&self.path, file, expected) {
            Ok((file, stamp)) => self.is_saved(file, stamp).map(|()| true),
            Err(problem) => {
                tracing::debug!(%problem, "the save waits");
                Ok(false)
            }
        }
    }

    /// The file on the disk has everything that the document has.
    fn is_saved(&mut self, file: Vec<u8>, stamp: Stamp) -> io::Result<()> {
        let hash = hash_of(&file);
        self.disk = Disk::Current(file, stamp);
        self.refused = None;
        let rev = self.document.rev();
        let effects = self.document.step(Input::Saved { rev });
        self.run_effects(effects)?;
        self.first_unsaved = None;
        self.last_unsaved = None;
        let rev = self.document.rev();
        self.writable_log()?.saved(rev, &hash)
    }

    /// Someone chose which version stays in the file. The other one goes beside it first, so none is
    /// lost whatever fails here, and the question stays until all of it is done.
    fn settle(&mut self, mine: bool) -> io::Result<()> {
        let version = self.document.version(self.disk.file().ok()).pop();
        let (Some(Effect::Write { file: ours, .. }), Ok((theirs, stamp))) =
            (version, disk::read_file(&self.path))
        else {
            return Ok(());
        };
        let beside = if mine { &theirs } else { &ours };
        let name = match disk::put_beside(&self.path, beside) {
            Ok(name) => name,
            Err(problem) => {
                tracing::warn!(%problem, "no version could go beside the file");
                return Ok(());
            }
        };
        if mine {
            if !self.put(ours, stamp)? {
                return Ok(());
            }
        } else {
            let effects = self.document.step(Input::FileChanged {
                file: theirs.clone(),
                writer: OUTSIDE.to_owned(),
                whole: true,
            });
            if !effects.contains(&Effect::FileTaken) {
                return Ok(());
            }
            self.run_effects(effects)?;
            self.is_saved(theirs, stamp)?;
        }
        let effects = self.document.step(Input::Copied { name, mine });
        self.send_all(effects);
        Ok(())
    }

    fn start_new_journal(&mut self) -> io::Result<()> {
        let epoch = new_epoch()?;
        self.memory.keep(
            &self.path,
            memory::remembered(&self.remembered, self.document.seqs()),
        )?;
        self.journal = Log::Fresh(epoch);
        self.journal = Log::Active(Journal::start(
            &self.folder,
            &self.path,
            self.disk.file()?,
            epoch,
            self.document.rev(),
            self.document.seqs().clone(),
            self.document.file_ids(),
        )?);
        self.memory.forget(&self.path)?;
        let file = self.disk.file()?.to_vec();
        let effects = self.document.step(Input::Rebased { file, epoch });
        self.send_all(effects);
        Ok(())
    }

    fn refresh(&mut self) -> io::Result<Option<Stamp>> {
        let refused = self
            .refused
            .filter(|(_, rev, _)| *rev == self.document.rev());
        if refused.is_some_and(|(stamp, ..)| stamp.current(&self.path)) {
            return Ok(None);
        }
        let (file, stamp) = match disk::read_file(&self.path) {
            Ok(found) => found,
            Err(problem) => {
                tracing::debug!(%problem, "waiting for the outside edit");
                return Ok(None);
            }
        };
        let changed = match &self.disk {
            Disk::Current(known, _) if *known == file => None,
            Disk::Current(..) => Some(hash_of(&file)),
            Disk::Expected(expected) => Some(hash_of(&file)).filter(|hash| hash != expected),
        };
        if let Some(digest) = changed {
            if refused.is_some_and(|(_, _, prior)| prior == digest) {
                self.refused = Some((stamp, self.document.rev(), digest));
                return Ok(None);
            }
            let effects = self.document.step(Input::FileChanged {
                file: file.clone(),
                writer: OUTSIDE.to_owned(),
                whole: false,
            });
            if !effects.contains(&Effect::FileTaken) {
                self.refused = Some((stamp, self.document.rev(), digest));
                self.send_all(effects);
                return Ok(None);
            }
            self.run_effects(effects)?;
        }
        self.refused = None;
        self.disk = Disk::Current(file, stamp);
        Ok(Some(stamp))
    }

    fn close_pipes(&mut self, reason: ClosedReason) {
        let effects = self.document.step(Input::Closing { reason });
        self.send_all(effects);
    }

    fn finish(&mut self, reason: ClosedReason) -> io::Result<()> {
        if matches!(self.journal, Log::Active(_))
            && self.document.rev() == self.document.saved_rev()
            && !self
                .disk
                .stamp()
                .is_some_and(|stamp| stamp.current(&self.path))
            && self.refresh()?.is_none()
        {
            self.close_pipes(reason);
            return Ok(());
        }
        self.save()?;
        self.close_pipes(reason);
        self.remove_clean_journal();
        Ok(())
    }

    fn remove_clean_journal(&mut self) {
        if self.document.rev() != self.document.saved_rev() {
            return;
        }
        let Log::Active(journal) = std::mem::replace(&mut self.journal, Log::Recovery) else {
            return;
        };
        let clients = memory::remembered(&self.remembered, self.document.seqs());
        match self.memory.keep(&self.path, clients) {
            Ok(()) => journal.remove(),
            Err(problem) => {
                tracing::warn!(%problem, "the journal stays, as only it knows what the document took");
            }
        }
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
