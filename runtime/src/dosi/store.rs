use std::{
    collections::VecDeque,
    io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{DosiEntry, DosiLog, DosiRecord, conversation};

const LOG: &str = "log.jsonl";
pub(super) const SHARED: &str = "shared";
const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
const KEEP_LOG_BYTES: u64 = MAX_LOG_BYTES / 2;
const MAX_MARKS: usize = 1024;
const MAX_HELD_MARKS: usize = 4 * MAX_MARKS;
const MAX_MARKS_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Marks {
    floor: Option<String>,
    settled: Done,
    withdrawn: VecDeque<String>,
    answered: Done,
    /// The person spoke last on this device, and did not see yet what Dosi made of it.
    #[serde(default)]
    awaited: bool,
    #[serde(skip)]
    unsaved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Done {
    kept: VecDeque<String>,
    through: Option<String>,
}

impl Done {
    fn has(&self, id: &str) -> bool {
        self.through.as_deref().is_some_and(|through| id <= through)
            || self.kept.iter().any(|kept| kept == id)
    }

    fn add(&mut self, id: &str) -> bool {
        if self.has(id) {
            return false;
        }
        self.kept.push_back(id.to_owned());
        true
    }

    fn trim(&mut self, waiting: Option<&str>) {
        let held = |kept: &str| waiting.is_some_and(|waiting| kept >= waiting);
        while self.kept.len() > MAX_MARKS {
            if self.kept.len() <= MAX_HELD_MARKS
                && self.kept.front().is_some_and(|front| held(front))
            {
                break;
            }
            let Some(oldest) = self.kept.pop_front() else {
                break;
            };
            let past = conversation::time_of(&oldest)
                .is_some_and(|at| at <= crate::clock::now_signed_ms());
            if past
                && !held(&oldest)
                && self
                    .through
                    .as_deref()
                    .is_none_or(|through| oldest.as_str() > through)
            {
                self.through = Some(oldest);
            }
        }
    }
}

impl Marks {
    pub(super) fn floor(&self) -> Option<&str> {
        self.floor.as_deref()
    }

    pub(super) fn below(&self, conversation: &str) -> bool {
        self.floor
            .as_deref()
            .is_some_and(|floor| conversation < floor)
    }

    pub(super) fn raise(&mut self, conversation: &str) -> bool {
        if self
            .floor
            .as_deref()
            .is_some_and(|floor| floor >= conversation)
        {
            return false;
        }
        self.floor = Some(conversation.to_owned());
        self.unsaved = true;
        true
    }

    pub(super) fn settled(&self, turn: &str) -> bool {
        self.settled.has(turn)
    }

    pub(super) fn settle(&mut self, turn: &str) {
        self.unsaved |= self.settled.add(turn);
    }

    pub(super) fn withdrawn(&self, turn: &str) -> bool {
        self.withdrawn.iter().any(|known| known == turn)
    }

    pub(super) fn withdraw(&mut self, turn: &str) {
        if !self.withdrawn(turn) {
            self.withdrawn.push_back(turn.to_owned());
            self.unsaved = true;
        }
    }

    pub(super) fn answered(&self, item: &str) -> bool {
        self.answered.has(item)
    }

    pub(super) fn answer(&mut self, item: &str) {
        self.unsaved |= self.answered.add(item);
    }

    pub(super) const fn awaited(&self) -> bool {
        self.awaited
    }

    pub(super) fn wait(&mut self, awaited: bool) {
        self.unsaved |= std::mem::replace(&mut self.awaited, awaited) != awaited;
    }

    /// Whether they changed since the last time that this was asked.
    pub(super) fn take_change(&mut self) -> bool {
        std::mem::take(&mut self.unsaved)
    }

    pub(super) fn trim(&mut self, waiting: Option<&str>) {
        self.settled.trim(waiting);
        self.answered.trim(None);
        self.withdrawn.retain_back(MAX_MARKS);
    }
}

#[derive(Clone, Copy)]
pub(super) enum Book {
    Local,
    Shared(Uuid),
}

pub(super) struct Store {
    pub(super) root: PathBuf,
}

fn log_tail(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(limit + 1);
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut reader = BufReader::new(file.take(len - start));
    if len > limit {
        reader.skip_until(b'\n')?;
    }
    let mut bytes = Vec::with_capacity(len.min(limit) as usize);
    reader.read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Store {
    pub(super) fn open(data_root: &Path) -> Self {
        let root = data_root.join("dosi");
        for folder in [root.clone(), root.join(SHARED)] {
            if let Err(error) = kodosi_os::fs::create_private_dir(&folder) {
                tracing::warn!(%error, "Dosi's storage was not made");
            }
        }
        Self { root }
    }

    pub(super) fn outbox(&self, user: Uuid, device: &str) -> super::outbox::Outbox {
        let device = crate::hex::hex(device.as_bytes());
        let path = self
            .root
            .join(SHARED)
            .join(format!("{user}.{device}.outbox.json"));
        super::outbox::Outbox::open(path)
    }

    fn marks_path(&self, user: Uuid) -> PathBuf {
        self.root.join(SHARED).join(format!("{user}.marks.json"))
    }

    pub(super) fn marks(&self, user: Uuid) -> Marks {
        let mut bytes = Vec::new();
        std::fs::File::open(self.marks_path(user))
            .and_then(|file| file.take(MAX_MARKS_BYTES).read_to_end(&mut bytes))
            .ok()
            .and_then(|_| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(super) fn set_marks(&self, user: Uuid, marks: &Marks) {
        let written = serde_json::to_vec(marks)
            .map_err(std::io::Error::from)
            .and_then(|bytes| kodosi_os::fs::write_private(&self.marks_path(user), &bytes));
        if let Err(error) = written {
            tracing::warn!(%error, "Dosi's marks of the conversation were not saved");
        }
    }

    fn path(&self, book: Book) -> PathBuf {
        match book {
            Book::Local => self.root.join(LOG),
            Book::Shared(user) => self.root.join(SHARED).join(format!("{user}.jsonl")),
        }
    }

    pub(super) fn log(&self, book: Book) -> DosiLog {
        let path = self.path(book);
        let (bytes, reset) = match log_tail(&path, MAX_LOG_BYTES) {
            Ok(bytes) => (bytes, false),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && matches!(book, Book::Shared(_)) =>
            {
                let Ok(previous) = log_tail(&path.with_extension("previous.jsonl"), MAX_LOG_BYTES)
                else {
                    return DosiLog::default();
                };
                (previous, true)
            }
            Err(_) => return DosiLog::default(),
        };
        let entries = bytes
            .split_inclusive(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice::<DosiEntry>(line).ok())
            .collect::<Vec<_>>();
        DosiLog {
            sequence: entries.last().map_or(0, |entry| entry.sequence),
            entries,
            reset,
            ..DosiLog::default()
        }
    }

    // A missing active file beside a previous one means the full read is still pending,
    // even if the network already recorded the new destination before a restart.
    pub(super) fn archive(&self, user: Uuid) -> io::Result<()> {
        let path = self.path(Book::Shared(user));
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(info) if !info.is_file() => Err(io::ErrorKind::InvalidData.into()),
            Ok(info) if info.len() == 0 => Ok(()),
            Ok(_) => std::fs::rename(&path, path.with_extension("previous.jsonl")),
        }
    }

    pub(super) fn replace(&self, user: Uuid, entries: &[DosiEntry]) -> io::Result<()> {
        let bytes = Self::encode(entries)?;
        let kept = if bytes.len() as u64 > MAX_LOG_BYTES {
            Self::compacted(&bytes)?
        } else {
            &bytes
        };
        kodosi_os::fs::write_private(&self.path(Book::Shared(user)), kept)
    }

    fn encode(entries: &[DosiEntry]) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        for entry in entries {
            serde_json::to_writer(&mut bytes, entry)?;
            bytes.push(b'\n');
        }
        Ok(bytes)
    }

    pub(super) fn append(&self, book: Book, entries: &[DosiEntry]) {
        if entries.is_empty() {
            return;
        }
        let path = self.path(book);
        let appended = Self::encode(entries).and_then(|bytes| {
            let mut file = kodosi_os::fs::append_private(&path)?;
            file.write_all(&bytes)?;
            file.metadata()
        });
        let metadata = match appended {
            Ok(metadata) => metadata,
            Err(error) => {
                tracing::warn!(%error, "Dosi's conversation was not saved");
                return;
            }
        };
        if metadata.len() > MAX_LOG_BYTES
            && let Err(error) = Self::compact(&path)
        {
            tracing::warn!(%error, "Dosi's conversation was not compacted");
        }
    }

    fn compact(path: &Path) -> io::Result<()> {
        let bytes = log_tail(path, KEEP_LOG_BYTES)?;
        kodosi_os::fs::write_private(path, Self::compacted(&bytes)?)
    }

    fn compacted(bytes: &[u8]) -> io::Result<&[u8]> {
        let mut kept = 0;
        for line in bytes
            .split_inclusive(|byte| *byte == b'\n')
            .rev()
            .take(conversation::MAX_ITEMS * 2)
        {
            if (kept + line.len()) as u64 > KEEP_LOG_BYTES {
                break;
            }
            kept += line.len();
            if let Ok(entry) = serde_json::from_slice::<DosiEntry>(line)
                && matches!(entry.record, DosiRecord::Begin { .. })
            {
                break;
            }
        }
        if kept == 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(&bytes[bytes.len() - kept..])
    }
}
