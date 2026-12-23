use std::{
    collections::HashMap,
    io::{self, Write as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use document::{FileIds, Hash, Restored, Rev, Seq};
use serde::{Deserialize, Serialize};

use crate::{
    disk,
    memory::{self, Memory},
};

const ORIGINAL: &str = "original";
const RECORDS: &str = "records";
const META: &str = "meta.json";
const CHANGE: u8 = 0;
const SAVED: u8 = 1;
const HEADER: usize = 1 + 4;
const ORPHANED_UNSAVED_KEPT: Duration = Duration::from_hours(24 * 14);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    path: PathBuf,
    epoch: u64,
    first_rev: Rev,
    seqs: HashMap<String, Seq>,
    ids: FileIds,
}

pub(crate) struct Found {
    pub original: Vec<u8>,
    pub restored: Restored,
    pub records: Vec<Vec<u8>>,
    pub saved_hash: Option<Hash>,
    pub whole: u64,
}

pub(crate) struct Journal {
    folder: PathBuf,
    records: std::fs::File,
    bytes: u64,
}

pub(crate) fn private_folder(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open_records(folder: &Path) -> io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(RECORDS))
}

fn discard(folder: &Path) -> io::Result<()> {
    for name in [RECORDS, META] {
        if let Err(problem) = std::fs::remove_file(folder.join(name))
            && problem.kind() != io::ErrorKind::NotFound
        {
            return Err(problem);
        }
    }
    match std::fs::remove_dir_all(folder) {
        Err(problem) if problem.kind() != io::ErrorKind::NotFound => Err(problem),
        _ => Ok(()),
    }
}

pub(crate) fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("new");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_data()?;
    std::fs::rename(&temporary, path)
}

impl Journal {
    pub(crate) fn start(
        folder: &Path,
        path: &Path,
        file: &[u8],
        epoch: u64,
        first_rev: Rev,
        seqs: HashMap<String, Seq>,
        ids: FileIds,
    ) -> io::Result<Self> {
        discard(folder)?;
        private_folder(folder)?;
        write_replacing(&folder.join(ORIGINAL), file)?;
        let meta = Meta {
            path: path.to_owned(),
            epoch,
            first_rev,
            seqs,
            ids,
        };
        write_replacing(&folder.join(META), &serde_json::to_vec(&meta)?)?;
        Self::resume(folder, 0)
    }

    pub(crate) fn find(folder: &Path, path: &Path) -> io::Result<Option<Found>> {
        let Some(meta) = read_meta(folder)? else {
            return Ok(None);
        };
        if meta.path != path {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let original = std::fs::read(folder.join(ORIGINAL))?;
        let bytes = std::fs::read(folder.join(RECORDS))?;
        let mut records = Vec::new();
        let mut saved = Vec::new();
        let mut saved_hash = None;
        let whole = scan(&bytes, meta.first_rev, |record| {
            match record {
                Record::Change { body, .. } => records.push(body.to_vec()),
                Record::Saved { rev, hash } => {
                    saved.push(rev);
                    saved_hash = Some(hash);
                }
            }
            Ok(())
        })?;
        Ok(Some(Found {
            whole: whole as u64,
            original,
            restored: Restored {
                epoch: meta.epoch,
                first_rev: meta.first_rev,
                seqs: meta.seqs,
                ids: meta.ids,
                saved,
            },
            records,
            saved_hash,
        }))
    }

    pub(crate) fn resume(folder: &Path, whole: u64) -> io::Result<Self> {
        let file = open_records(folder)?;
        if file.metadata()?.len() > whole {
            std::fs::OpenOptions::new()
                .write(true)
                .open(folder.join(RECORDS))?
                .set_len(whole)?;
        }
        Ok(Self {
            folder: folder.to_owned(),
            records: file,
            bytes: whole,
        })
    }

    fn record(&mut self, kind: u8, body: &[u8]) -> io::Result<()> {
        let length = u32::try_from(body.len()).map_err(io::Error::other)?;
        let mut record = Vec::with_capacity(HEADER + body.len());
        record.push(kind);
        record.extend_from_slice(&length.to_be_bytes());
        record.extend_from_slice(body);
        self.records.write_all(&record)?;
        self.bytes += record.len() as u64;
        Ok(())
    }

    pub(crate) fn append(&mut self, change: &[u8]) -> io::Result<()> {
        self.record(CHANGE, change)
    }

    pub(crate) fn sync(&self) -> io::Result<()> {
        self.records.sync_data()
    }

    pub(crate) fn saved(&mut self, rev: Rev, hash: &Hash) -> io::Result<()> {
        let mut body = rev.to_be_bytes().to_vec();
        body.extend_from_slice(hash);
        self.record(SAVED, &body)?;
        self.sync()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) fn remove(self) {
        drop(self.records);
        if let Err(problem) = discard(&self.folder) {
            tracing::warn!(%problem, "a journal did not go away completely");
        }
    }
}

fn read_meta(folder: &Path) -> io::Result<Option<Meta>> {
    // A log is created last and removed first. Metadata alone may hold
    // older client sequences than the ones already saved on clean close.
    let records = match std::fs::metadata(folder.join(RECORDS)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let bytes = match std::fs::read(folder.join(META)) {
        Err(error) if records.len() == 0 && error.kind() == io::ErrorKind::NotFound => {
            return Ok(None);
        }
        result => result?,
    };
    match serde_json::from_slice(&bytes) {
        Ok(meta) => Ok(Some(meta)),
        Err(_) if records.len() == 0 => Ok(None),
        Err(error) => Err(error.into()),
    }
}

enum Record<'a> {
    Change { rev: Rev, body: &'a [u8] },
    Saved { rev: Rev, hash: Hash },
}

fn next_record(bytes: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&[kind, a, b, c, d], tail) = bytes.split_first_chunk::<HEADER>()?;
    let length = u32::from_be_bytes([a, b, c, d]) as usize;
    let (body, tail) = tail.split_at_checked(length)?;
    Some((kind, body, tail))
}

fn scan(
    bytes: &[u8],
    first: Rev,
    mut visit: impl FnMut(Record<'_>) -> io::Result<()>,
) -> io::Result<usize> {
    let mut rest = bytes;
    let mut rev = first;
    let mut saved = first;
    let invalid = io::ErrorKind::InvalidData;
    while let Some((kind, body, tail)) = next_record(rest) {
        match kind {
            CHANGE => {
                rev = rev.checked_add(1).ok_or(invalid)?;
                visit(Record::Change { rev, body })?;
            }
            SAVED => {
                let (stamp, hash) = body.split_first_chunk::<8>().ok_or(invalid)?;
                let stamp = Rev::from_be_bytes(*stamp);
                if !(saved..=rev).contains(&stamp) {
                    return Err(invalid.into());
                }
                saved = stamp;
                visit(Record::Saved {
                    rev: saved,
                    hash: Hash::try_from(hash).map_err(|_| invalid)?,
                })?;
            }
            _ => return Err(invalid.into()),
        }
        rest = tail;
    }
    Ok(bytes.len() - rest.len())
}

#[derive(Deserialize)]
struct ChangeHead {
    rev: Rev,
    client: String,
    seq: Seq,
}

struct Summary {
    rev: Rev,
    saved_rev: Rev,
    saved_hash: Option<Hash>,
}

fn summarize(bytes: &[u8], first: Rev, seqs: &mut HashMap<String, Seq>) -> io::Result<Summary> {
    let mut rev = first;
    let mut saved_rev = first;
    let mut saved_hash = None;
    scan(bytes, first, |record| {
        match record {
            Record::Change {
                rev: expected,
                body,
            } => {
                let changed: ChangeHead = serde_json::from_slice(document::journal_parts(body).0)?;
                if changed.rev != expected {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                rev = changed.rev;
                if changed.seq > 0 {
                    seqs.insert(changed.client, changed.seq);
                }
            }
            Record::Saved { rev, hash } => {
                saved_rev = rev;
                saved_hash = Some(hash);
            }
        }
        Ok(())
    })?;
    Ok(Summary {
        rev,
        saved_rev,
        saved_hash,
    })
}

enum Inspection {
    Keep,
    Discard,
    Clean {
        path: PathBuf,
        seqs: HashMap<String, Seq>,
    },
}

pub(crate) fn sweep(state_folder: &Path, memory: &Memory) {
    sweep_at(state_folder, memory, SystemTime::now());
}

fn sweep_at(state_folder: &Path, memory: &Memory, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(state_folder) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let folder = entry.path();
        let remembered = match inspect(&folder, now) {
            Inspection::Keep => continue,
            Inspection::Discard => Ok(()),
            Inspection::Clean { path, seqs } => {
                // Only the journal knows what the document took, so it goes after that is written down.
                let clients = memory::remembered(&memory.recall(&path), &seqs);
                memory.keep(&path, clients)
            }
        };
        if let Err(problem) = remembered.and_then(|()| discard(&folder)) {
            tracing::warn!(%problem, "the journal of a closed document stays");
        }
    }
}

fn inspect(folder: &Path, now: SystemTime) -> Inspection {
    let meta = match read_meta(folder) {
        Ok(Some(meta)) => meta,
        Ok(None) => return Inspection::Discard,
        Err(_) => return Inspection::Keep,
    };
    let Ok(bytes) = std::fs::read(folder.join(RECORDS)) else {
        return Inspection::Keep;
    };
    if !folder.join(ORIGINAL).is_file() {
        return Inspection::Keep;
    }
    let mut seqs = meta.seqs;
    let Ok(summary) = summarize(&bytes, meta.first_rev, &mut seqs) else {
        return Inspection::Keep;
    };
    if summary.rev == summary.saved_rev {
        if let Some(expected) = summary.saved_hash {
            match disk::read_file(&meta.path) {
                Ok((file, _)) if disk::hash_of(&file) == expected => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                _ => return Inspection::Keep,
            }
        }
        return Inspection::Clean {
            path: meta.path,
            seqs,
        };
    }
    match std::fs::metadata(&meta.path) {
        Err(problem) if problem.kind() == io::ErrorKind::NotFound => {
            let expired = journal_modified(folder).is_some_and(|modified| {
                now.duration_since(modified)
                    .is_ok_and(|age| age >= ORPHANED_UNSAVED_KEPT)
            });
            if expired {
                Inspection::Discard
            } else {
                Inspection::Keep
            }
        }
        _ => Inspection::Keep,
    }
}

fn journal_modified(folder: &Path) -> Option<SystemTime> {
    [RECORDS, META]
        .into_iter()
        .filter_map(|name| std::fs::metadata(folder.join(name)).ok()?.modified().ok())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn journal(folder: &Path, path: &Path, first: Rev, taken: Seq) -> Journal {
        let seqs = HashMap::from([("ana".to_owned(), taken)]);
        Journal::start(folder, path, b"file", 7, first, seqs, ids()).unwrap()
    }

    fn ids() -> FileIds {
        FileIds {
            last_number: 5,
            aliases: [(1, "tab".to_owned())].into(),
        }
    }

    #[test]
    fn a_torn_journal_gives_every_whole_record_and_takes_new_edits() {
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        let mut journal = journal(&folder, path, 0, 3);
        journal.append(b"first").unwrap();
        let first = journal.bytes() as usize;
        journal.append(b"second").unwrap();
        let second = journal.bytes() as usize;
        journal.saved(2, &[9; 32]).unwrap();
        drop(journal);
        let records = folder.join(RECORDS);
        let whole = std::fs::read(&records).unwrap();
        for cut in 0..=whole.len() {
            std::fs::write(&records, &whole[..cut]).unwrap();
            let mut expected = Vec::new();
            for (end, record) in [(first, b"first".to_vec()), (second, b"second".to_vec())] {
                expected.extend((cut >= end).then_some(record));
            }
            let saved = cut == whole.len();
            let found = Journal::find(&folder, path).unwrap().unwrap();
            assert_eq!(found.records, expected, "cut {cut}");
            assert_eq!(found.saved_hash, saved.then_some([9; 32]));
            assert_eq!(found.original, b"file");
            let restored = Restored {
                epoch: 7,
                first_rev: 0,
                seqs: [("ana".to_owned(), 3)].into(),
                ids: ids(),
                saved: saved.then_some(2).into_iter().collect(),
            };
            assert_eq!(found.restored, restored);
            let mut journal = Journal::resume(&folder, found.whole).unwrap();
            journal.append(b"next").unwrap();
            expected.push(b"next".to_vec());
            let found = Journal::find(&folder, path).unwrap().unwrap();
            assert_eq!(found.records, expected, "cut {cut}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_journal_that_will_not_go_never_lends_its_records_to_a_new_one() {
        use std::os::unix::fs::PermissionsExt as _;
        let state = tempfile::tempdir().unwrap();
        let folder = state.path().join("one");
        let path = Path::new("/files/a.docx");
        journal(&folder, path, 0, 0).append(b"change").unwrap();
        let stuck = folder.join("stuck");
        std::fs::create_dir(&stuck).unwrap();
        std::fs::write(stuck.join("left"), b"").unwrap();
        let allow = |mode| {
            std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o500);
        let (seqs, ids) = (HashMap::new(), FileIds::default());
        drop(Journal::start(&folder, path, b"saved", 8, 1, seqs, ids));
        let found = Journal::find(&folder, path).unwrap();
        allow(0o700);
        assert!(found.is_none_or(|found| found.records.is_empty()));
    }

    #[test]
    fn a_sweep_takes_only_the_journals_that_hold_nothing_unsaved() {
        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        let memory = Memory::new(state.clone());
        let here = root.path().join("here");
        std::fs::write(&here, b"live").unwrap();
        let gone = |name: &str| root.path().join(name);
        let edit = br#"{"rev":1,"client":"ana","seq":4,"body":[]}"#;
        let new = |name: &str, path: &Path, first| journal(&state.join(name), path, first, 1);

        drop(new("unedited", &gone("unedited"), 0));
        let mut saved = new("saved", &gone("saved"), 0);
        saved.append(edit).unwrap();
        saved.saved(1, &[7; 32]).unwrap();
        // A clean-up was interrupted after it had written down what each client sent.
        drop(new("interrupted", &gone("interrupted"), 0));
        std::fs::remove_file(state.join("interrupted").join(RECORDS)).unwrap();
        let taken = HashMap::from([("ana".to_owned(), 2)]);
        let taken = memory::remembered(&HashMap::new(), &taken);
        memory.keep(&gone("interrupted"), taken).unwrap();

        let mut replaced = new("replaced", &here, 0);
        replaced.append(edit).unwrap();
        replaced.saved(1, &[8; 32]).unwrap();
        new("gap", &here, 1).append(edit).unwrap();
        new("unsaved", &here, 0).append(edit).unwrap();
        new("unsaved-gone", &gone("lost"), 0).append(edit).unwrap();
        new("without-meta", &here, 0).append(edit).unwrap();
        std::fs::remove_file(state.join("without-meta").join(META)).unwrap();
        let mut early = new("saved-too-early", &here, 0);
        early.saved(1, &[9; 32]).unwrap();
        early.append(edit).unwrap();

        let there = |name: &str| state.join(name).exists();
        sweep_at(&state, &memory, SystemTime::now());
        for name in ["unedited", "saved", "interrupted"] {
            assert!(!there(name), "{name}");
        }
        for name in ["replaced", "gap", "unsaved", "unsaved-gone"] {
            assert!(there(name), "{name}");
        }
        for name in ["without-meta", "saved-too-early"] {
            assert!(there(name), "{name}");
            assert!(Journal::find(&state.join(name), &here).is_err(), "{name}");
        }
        for (name, seq) in [("saved", 4), ("interrupted", 2)] {
            assert_eq!(memory::seqs_of(&memory.recall(&gone(name)))["ana"], seq);
        }

        let modified = journal_modified(&state.join("unsaved-gone")).unwrap();
        let expiry = modified + ORPHANED_UNSAVED_KEPT;
        for time in [expiry - Duration::from_nanos(1), expiry] {
            sweep_at(&state, &memory, time);
            assert!(there("unsaved"));
            assert_eq!(there("unsaved-gone"), time < expiry);
        }
    }
}
