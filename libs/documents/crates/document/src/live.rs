use std::{collections::HashMap, sync::Arc};

use crate::{
    contract::{ClosedReason, Rev, Seq, Viewer},
    format::{FileIds, Unwritable},
};

pub const MOST_HISTORY_BYTES: u64 = 64 * 1024 * 1024;

pub type PipeId = u64;

pub fn journal_parts(record: &[u8]) -> (&[u8], Option<&[u8]>) {
    match record.iter().position(|byte| *byte == b'\n') {
        Some(end) => (&record[..end], Some(&record[end + 1..])),
        None => (record, None),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    Connected {
        pipe: PipeId,
        viewer: Viewer,
        recovery: bool,
    },
    Message {
        pipe: PipeId,
        frame: Vec<u8>,
    },
    Left {
        pipe: PipeId,
    },
    FileChanged {
        file: Vec<u8>,
        writer: String,
        /// Whatever was changed here: that is in another file now.
        whole: bool,
    },
    Saved {
        rev: Rev,
    },
    SaveWaits,
    /// The version that did not stay in the file has this name beside it.
    Copied {
        name: String,
        mine: bool,
    },
    Rebased {
        file: Vec<u8>,
        epoch: u64,
    },
    Closing {
        reason: ClosedReason,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    Send {
        to: Vec<PipeId>,
        frame: Arc<[u8]>,
        catchup: bool,
    },
    Drop {
        pipe: PipeId,
    },
    Append(Vec<u8>),
    Unsaved,
    FileTaken,
    Write {
        rev: Rev,
        file: Vec<u8>,
    },
    /// This revision does not fit the file, however often it is tried.
    Unwritable(Unwritable),
    /// Someone chose which version stays in the file. The other one goes beside it.
    Settle {
        mine: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Restored {
    pub epoch: u64,
    pub first_rev: Rev,
    pub seqs: HashMap<String, Seq>,
    pub ids: FileIds,
    pub saved: Vec<Rev>,
}

pub trait Live: Send {
    fn step(&mut self, input: Input) -> Vec<Effect>;
    fn save(&mut self, file: &[u8]) -> Vec<Effect>;
    /// Writes the document as it is here over the file that it knew last, or over its first one.
    fn version(&mut self, file: Option<&[u8]>) -> Vec<Effect>;
    fn rev(&self) -> Rev;
    fn saved_rev(&self) -> Rev;
    fn needs_seal(&self) -> bool;
    fn seqs(&self) -> &HashMap<String, Seq>;
    fn file_ids(&self) -> FileIds;
    fn is_empty(&self) -> bool;
}
