//! How a document opens: as its file is, or with what its journal has more.

use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use document::{Hash, Live};
use tokio::{sync::mpsc, time::Instant};

use super::{CLOSE_AFTER, COMMANDS, Disk, Log, Task, new_epoch};
use crate::{
    OpenError, Worker,
    disk::{self, hash_of},
    formats::Opener,
    journal::{Found, Journal},
    memory::{self, Memory, Remembered},
};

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
    let now = Instant::now();
    let unsaved = (document.rev() != document.saved_rev()).then_some((now, now));
    let (commands, incoming) = mpsc::channel(COMMANDS);
    let task = Task {
        document,
        journal,
        path,
        folder,
        disk,
        refused: None,
        pipes: HashMap::new(),
        unsaved,
        retry_at: None,
        close_at: Some(now + CLOSE_AFTER),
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
