//! A document that Ana edits while another program writes its file. The tests of each format share it, and
//! after each step a restart from the journal has to give the same document.
#![allow(dead_code, reason = "each format needs another part of it")]

use std::collections::HashMap;

use document::{
    CONTRACT, Catchup, Document, Effect, Format, Frame, Input, Live as _, RefusedReason, Restored,
    Rev, ToClient, ToDocument, Viewer, contract,
};
use serde_json::Value;

pub struct Open<F: Format> {
    live: Document<F>,
    file: Vec<u8>,
    start: Restored,
    records: Vec<Vec<u8>>,
    seq: u64,
}

fn sent(message: &ToDocument) -> Input {
    Input::Message {
        pipe: 1,
        frame: contract::encode_message(message),
    }
}

fn is_same<F: Format>(one: &Document<F>, other: &Document<F>) -> bool {
    let look = |document: &Document<F>| {
        (
            document.rev(),
            document.needs_seal(),
            F::snapshot(document.model()),
        )
    };
    look(one) == look(other)
}

impl<F: Format> Open<F> {
    pub fn new(file: &[u8]) -> Self {
        let mut live = Document::open(file.to_vec(), 1, HashMap::new()).unwrap();
        live.step(Input::Connected {
            pipe: 1,
            viewer: Viewer {
                id: "ana".to_owned(),
                name: "Ana".to_owned(),
                can_edit: true,
            },
            recovery: false,
        });
        live.step(sent(&ToDocument::Join {
            contract: CONTRACT,
            client: "ana".to_owned(),
            epoch: 0,
            rev: 0,
            fresh: true,
        }));
        Self {
            live,
            file: file.to_vec(),
            start: Restored {
                epoch: 1,
                ..Restored::default()
            },
            records: Vec::new(),
            seq: 0,
        }
    }

    pub fn model(&self) -> &F::Model {
        self.live.model()
    }

    pub fn rev(&self) -> Rev {
        self.live.rev()
    }

    /// What Ben sees, who opens the document now.
    pub fn opened(&mut self) -> Value {
        self.live.step(Input::Connected {
            pipe: 2,
            viewer: Viewer {
                id: "ben".to_owned(),
                name: "Ben".to_owned(),
                can_edit: false,
            },
            recovery: false,
        });
        let join = ToDocument::Join {
            contract: CONTRACT,
            client: "ben".to_owned(),
            epoch: 0,
            rev: 0,
            fresh: true,
        };
        let effects = self.live.step(Input::Message {
            pipe: 2,
            frame: contract::encode_message(&join),
        });
        self.live.step(Input::Left { pipe: 2 });
        let mut snapshots = effects.iter().filter_map(|effect| match effect {
            Effect::Send { frame, .. } => match contract::decode(frame) {
                Ok(Frame::Message(ToClient::Joined {
                    catchup: Catchup::Snapshot { snapshot },
                    ..
                })) => Some(snapshot),
                _ => None,
            },
            _ => None,
        });
        snapshots.next().unwrap()
    }

    pub fn needs_seal(&self) -> bool {
        self.live.needs_seal()
    }

    /// Ana changes the document as it is now.
    pub fn edit(&mut self, change: Value) {
        assert_eq!(self.change(self.rev(), change), None);
    }

    /// Ana changes what she saw at this revision. Says why it was refused.
    pub fn change(&mut self, base: Rev, body: Value) -> Option<RefusedReason> {
        let seq = self.seq + 1;
        let change = ToDocument::Change { seq, base, body };
        let effects = self.live.step(sent(&change));
        let refused = effects.iter().find_map(|effect| match effect {
            Effect::Send { frame, .. } => match contract::decode(frame) {
                Ok(Frame::Message(ToClient::Refused { reason, .. })) => Some(reason),
                _ => None,
            },
            _ => None,
        });
        self.seq += u64::from(refused.is_none());
        self.keep(effects);
        refused
    }

    /// Like `change`, for one that has to be refused and has to leave the document as it was.
    pub fn refused(&mut self, base: Rev, change: Value) -> RefusedReason {
        let known = serde_json::from_value::<F::Change>(change.clone());
        assert!(known.is_ok(), "{change} is no change");
        let before = self.restarted();
        let Some(reason) = self.change(base, change.clone()) else {
            panic!("{change} was taken");
        };
        assert!(is_same(&before, &self.live), "{change} left something");
        reason
    }

    /// Another program writes the file. Says whether the document took it.
    pub fn outside(&mut self, file: &[u8]) -> bool {
        let written = Input::FileChanged {
            file: file.to_vec(),
            writer: "Office".to_owned(),
            whole: false,
        };
        let mut restarted = self.restarted();
        restarted.step(written.clone());
        let effects = self.live.step(written);
        assert!(
            is_same(&restarted, &self.live),
            "a restart merges otherwise"
        );
        let taken = effects.contains(&Effect::FileTaken);
        self.keep(effects);
        taken
    }

    /// What a save makes of the file on the disk.
    pub fn save(&mut self, disk: &[u8]) -> Vec<u8> {
        let effects = self.live.save(disk);
        assert!(
            self.restarted().save(disk) == effects,
            "a restart saves otherwise"
        );
        let Ok([Effect::Write { rev, file }]) = <[Effect; 1]>::try_from(effects) else {
            panic!("there is nothing to save");
        };
        let effects = self.live.step(Input::Saved { rev });
        self.start.saved.push(self.live.rev());
        self.keep(effects);
        file
    }

    /// The journal starts anew from the saved file.
    pub fn rotate(&mut self, file: &[u8]) {
        let epoch = self.start.epoch + 1;
        self.start = Restored {
            epoch,
            first_rev: self.rev(),
            seqs: self.live.seqs().clone(),
            ids: self.live.file_ids(),
            saved: Vec::new(),
        };
        self.file = file.to_vec();
        self.records.clear();
        self.live.step(Input::Rebased {
            file: file.to_vec(),
            epoch,
        });
    }

    fn restarted(&self) -> Document<F> {
        Document::restore(self.file.clone(), self.start.clone(), &self.records).unwrap()
    }

    fn keep(&mut self, effects: Vec<Effect>) {
        let record = |effect| match effect {
            Effect::Append(record) => Some(record),
            _ => None,
        };
        self.records.extend(effects.into_iter().filter_map(record));
        assert!(is_same(&self.restarted(), &self.live), "a restart loses it");
    }
}
