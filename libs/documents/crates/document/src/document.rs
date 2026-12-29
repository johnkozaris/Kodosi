mod file;
mod people;

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
};

use serde_json::Value;

use crate::{
    contract::{self, Changed, Rev, Seq, ToClient, Viewer},
    format::{Assets, FileIds, Format, Ordered, Unreadable},
    live::{Effect, Input, Live, MOST_HISTORY_BYTES, PipeId, Restored, journal_parts},
};

struct Seat {
    viewer: Viewer,
    recovery: bool,
    client: Option<String>,
    place: Value,
}

struct External<M> {
    saved: Rev,
    model: M,
}

pub struct Document<F: Format> {
    model: F::Model,
    assets: Assets,
    original: Vec<u8>,
    original_ids: FileIds,
    external: Option<External<F::Model>>,
    epoch: u64,
    first_rev: Rev,
    sealed_rev: Rev,
    rev: Rev,
    log: Vec<Ordered<F::Change>>,
    seqs: HashMap<String, Seq>,
    seats: BTreeMap<PipeId, Seat>,
    /// The file on the disk has the changes up to here, and later ones that came with it.
    saved_rev: Rev,
    saved_states: Vec<Rev>,
    waits: bool,
    asks: bool,
    /// What the document takes over from the file that it was just written into.
    follow_up: Option<F::Change>,
}

impl<F: Format> Live for Document<F> {
    fn step(&mut self, input: Input) -> Vec<Effect> {
        match input {
            Input::Connected {
                pipe,
                mut viewer,
                recovery,
            } => {
                viewer.can_edit &= !recovery;
                self.seats.insert(
                    pipe,
                    Seat {
                        viewer,
                        recovery,
                        client: None,
                        place: Value::Null,
                    },
                );
                Vec::new()
            }
            Input::Message { pipe, frame } => self.message(pipe, &frame),
            Input::Left { pipe } => self.left(pipe),
            Input::FileChanged {
                file,
                writer,
                whole,
            } => self.file_changed(&file, &writer, whole),
            Input::Saved { rev } => self.saved(rev),
            Input::SaveWaits => self.save_waits(),
            Input::Copied { name, mine } => {
                let copied = ToClient::Copied { name, mine };
                vec![send_to(self.joined_pipes().collect(), &copied)]
            }
            Input::Rebased { file, epoch } => self.rebased(file, epoch),
            Input::Closing { reason } => {
                let frame = contract::encode_message(&ToClient::Closed { reason });
                vec![Effect::Send {
                    to: self.seats.keys().copied().collect(),
                    frame: frame.into(),
                    catchup: false,
                }]
            }
        }
    }

    fn save(&mut self, file: &[u8]) -> Vec<Effect> {
        if self.rev == self.saved_rev {
            return Vec::new();
        }
        self.version(Some(file))
    }

    fn version(&mut self, file: Option<&[u8]>) -> Vec<Effect> {
        let saved = file.and_then(|_| self.log_index(self.saved_rev));
        let since = &self.log[saved.unwrap_or(0)..];
        let file = file.unwrap_or(&self.original);
        self.follow_up = F::follow_up(&self.model, file, since);
        match F::write(&self.model, file, since, &self.assets) {
            Ok(file) => vec![Effect::Write {
                rev: self.rev,
                file,
            }],
            Err(problem) => vec![Effect::Unwritable(problem)],
        }
    }

    fn rev(&self) -> Rev {
        self.rev
    }

    fn saved_rev(&self) -> Rev {
        self.saved_rev
    }

    fn needs_seal(&self) -> bool {
        // A short page operation can leave an entire previous PDF available for catch-up.
        // Rebase only after the new file is saved, just as for an oversized journal.
        self.sealed_rev > self.first_rev
            || F::base_asset(&self.model)
                .is_some_and(|current| self.assets.prior_bytes(&current) > MOST_HISTORY_BYTES)
    }

    fn seqs(&self) -> &HashMap<String, Seq> {
        &self.seqs
    }

    fn file_ids(&self) -> FileIds {
        F::file_ids(&self.model)
    }

    fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }
}

fn send_to(to: Vec<PipeId>, message: &ToClient) -> Effect {
    Effect::Send {
        to,
        frame: contract::encode_message(message).into(),
        catchup: false,
    }
}

impl<F: Format> Document<F> {
    pub fn open(
        file: Vec<u8>,
        epoch: u64,
        taken: HashMap<String, Seq>,
    ) -> Result<Self, Unreadable> {
        F::opens(&file)?;
        let mut document = Self::start(file, epoch, 0, FileIds::default())?;
        document.seqs = taken;
        Ok(document)
    }

    fn start(
        file: Vec<u8>,
        epoch: u64,
        first_rev: Rev,
        original_ids: FileIds,
    ) -> Result<Self, Unreadable> {
        let mut assets = Assets::default();
        let mut model = F::read(&file, &mut assets)?;
        F::match_ids(&mut model, &original_ids);
        Ok(Self {
            model,
            assets,
            original: file,
            original_ids,
            external: None,
            epoch,
            first_rev,
            sealed_rev: 0,
            rev: first_rev,
            log: Vec::new(),
            seqs: HashMap::new(),
            seats: BTreeMap::new(),
            saved_rev: first_rev,
            saved_states: vec![first_rev],
            waits: false,
            asks: false,
            follow_up: None,
        })
    }

    pub fn restore(
        original: Vec<u8>,
        restored: Restored,
        records: &[Vec<u8>],
    ) -> Result<Self, Unreadable> {
        let mut document = Self::start(original, restored.epoch, restored.first_rev, restored.ids)?;
        document.seqs = restored.seqs;
        let mut taken = (0, 0);
        for record in records {
            let (record, outside) = journal_parts(record);
            if let Some(bytes) = outside {
                let (base, file) = bytes.split_first_chunk().ok_or_else(|| {
                    Unreadable("the journal has an incomplete outside write".to_owned())
                })?;
                let saved = Rev::from_be_bytes(*base);
                if !(document.first_rev..=document.rev).contains(&saved) {
                    return Err(Unreadable(
                        "the outside write has an invalid base".to_owned(),
                    ));
                }
                let model = F::read(file, &mut document.assets)?;
                document.external = Some(External { saved, model });
                taken = (document.rev + 1, saved);
            }
            let changed: Changed = serde_json::from_slice(record)
                .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
            document.replay(changed)?;
        }
        for saved in restored.saved {
            if !(document.saved_rev..=document.rev).contains(&saved) {
                return Err(Unreadable(
                    "the journal has an invalid saved revision".to_owned(),
                ));
            }
            document.remember_save(saved);
        }
        let (rev, saved) = taken;
        if document.saved_rev < rev {
            document.saved_rev = saved;
        }
        Ok(document)
    }

    fn replay(&mut self, changed: Changed) -> Result<(), Unreadable> {
        if self.rev.checked_add(1) != Some(changed.rev) {
            return Err(Unreadable(
                "the journal has a break in its revision history".to_owned(),
            ));
        }
        let change: F::Change = serde_json::from_value(changed.body)
            .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
        let change = F::apply(&mut self.model, change, &[], &mut self.assets)
            .map_err(|error| Unreadable(format!("the journal is broken: {error}")))?;
        self.rev = changed.rev;
        if F::seals(&change) {
            self.sealed_rev = self.rev;
        }
        if changed.seq > 0 {
            self.seqs.insert(changed.client.clone(), changed.seq);
        }
        self.log.push(Ordered {
            rev: changed.rev,
            author: changed.author,
            client: changed.client,
            seq: changed.seq,
            read: changed.read,
            change,
        });
        Ok(())
    }

    pub fn model(&self) -> &F::Model {
        &self.model
    }

    /// The document for someone who opens it now, with the results of the changes since it was opened first or
    /// since another program wrote the file.
    fn with_results(&self) -> Cow<'_, F::Model> {
        let written = self.external.as_ref();
        let since = written.and_then(|external| self.log_index(external.saved));
        let file = || match written {
            Some(external) => Some(Cow::Borrowed(&external.model)),
            None => F::read(&self.original, &mut Assets::default())
                .ok()
                .map(Cow::Owned),
        };
        F::with_results(&self.model, file, &self.log[since.unwrap_or(0)..])
    }

    fn log_index(&self, rev: Rev) -> Option<usize> {
        let at = usize::try_from(rev.checked_sub(self.first_rev)?).ok()?;
        (at <= self.log.len()).then_some(at)
    }

    fn joined_pipes(&self) -> impl Iterator<Item = PipeId> {
        self.seats
            .iter()
            .filter(|(_, seat)| seat.client.is_some())
            .map(|(pipe, _)| *pipe)
    }
}
