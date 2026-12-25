use std::collections::{BTreeMap, HashMap, VecDeque};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    Assets, CONTRACT, Catchup, Changed, ClosedReason, Document, Effect, Format, Frame, Input,
    Live as _, Ordered, PipeId, Refused, RefusedReason, Restored, Rev, Seq, ToClient, ToDocument,
    Unreadable, Unwritable, Viewer, contract, journal_parts,
};

/// A format with cells, which have a name, and with lines, which only have a place.
struct Sheet;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Model {
    cells: BTreeMap<String, String>,
    lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Change {
    Set(String, String),
    Insert(usize, String),
    Seal,
}

impl Format for Sheet {
    type Model = Model;
    type Change = Change;
    type Part = Value;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        serde_json::from_slice(file).map_err(|error| Unreadable(error.to_string()))
    }

    fn snapshot(model: &Model) -> Value {
        json!(model)
    }

    fn apply(
        model: &mut Model,
        change: Change,
        since: &[Ordered<Change>],
        _assets: &mut Assets,
    ) -> Result<Change, Refused> {
        match &change {
            Change::Set(key, value) => {
                model.cells.insert(key.clone(), value.clone());
            }
            Change::Insert(at, line) => {
                let moved = |ordered: &Ordered<_>| matches!(ordered.change, Change::Insert(..));
                if since.iter().any(moved) {
                    return Err(Refused::Behind("lines moved".to_owned()));
                }
                model.lines.insert(*at, line.clone());
            }
            Change::Seal => {}
        }
        Ok(change)
    }

    fn compare(from: &Model, to: &Model) -> Vec<Change> {
        to.cells
            .iter()
            .filter(|(key, value)| from.cells.get(*key) != Some(value))
            .map(|(key, value)| Change::Set(key.clone(), value.clone()))
            .collect()
    }

    fn write(
        model: &Model,
        _file: &[u8],
        _since: &[Ordered<Change>],
        _assets: &Assets,
    ) -> Result<Vec<u8>, Unwritable> {
        serde_json::to_vec(model).map_err(|error| Unwritable(error.to_string()))
    }

    fn read_out(model: &Model, _part: &Value) -> Value {
        json!(model)
    }

    fn check(_model: &Model) -> Value {
        Value::Null
    }

    fn seals(change: &Change) -> bool {
        matches!(change, Change::Seal)
    }
}

fn empty_file() -> Vec<u8> {
    serde_json::to_vec(&Model::default()).unwrap()
}

fn set(key: &str, value: &str) -> Change {
    Change::Set(key.to_owned(), value.to_owned())
}

fn change(seq: Seq, base: Rev, change: &Change) -> ToDocument {
    let body = json!(change);
    ToDocument::Change { seq, base, body }
}

fn join(contract: u32, client: &str, epoch: u64, rev: Rev) -> ToDocument {
    ToDocument::Join {
        contract,
        client: client.to_owned(),
        epoch,
        rev,
        fresh: true,
    }
}

fn connected(pipe: PipeId, name: &str) -> Input {
    let viewer = Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    };
    Input::Connected {
        pipe,
        viewer,
        recovery: false,
    }
}

fn send(document: &mut Document<Sheet>, pipe: PipeId, message: &ToDocument) -> Vec<Effect> {
    let frame = contract::encode_message(message);
    document.step(Input::Message { pipe, frame })
}

fn heard(pipe: PipeId, effects: &[Effect]) -> Vec<ToClient> {
    let message = |effect: &Effect| match effect {
        Effect::Send { to, frame, .. } if to.contains(&pipe) => match contract::decode(frame) {
            Ok(Frame::Message(message)) => Some(message),
            _ => panic!("no message"),
        },
        _ => None,
    };
    effects.iter().filter_map(message).collect()
}

/// The document with Ana on pipe 1 and Ben on pipe 2.
fn shared() -> Document<Sheet> {
    let mut document = Document::open(empty_file(), 1, HashMap::new()).unwrap();
    for (pipe, name) in [(1, "ana"), (2, "ben")] {
        document.step(connected(pipe, name));
        send(&mut document, pipe, &join(CONTRACT, name, 0, 0));
    }
    document
}

/// A client that has one change on its way at a time, as the editors do.
#[derive(Default)]
struct View {
    name: String,
    /// None while the link is gone.
    pipe: Option<PipeId>,
    model: Model,
    epoch: u64,
    rev: Rev,
    seq: Seq,
    pending: Option<Change>,
    queued: VecDeque<Change>,
    outbox: VecDeque<ToDocument>,
    inbox: VecDeque<ToClient>,
}

impl View {
    fn send_pending(&mut self) {
        if let Some(pending) = &self.pending {
            self.outbox.push_back(change(self.seq, self.rev, pending));
        }
    }

    fn send_next(&mut self) {
        if self.pipe.is_some() && self.pending.is_none() && !self.queued.is_empty() {
            self.pending = self.queued.pop_front();
            self.seq += 1;
            self.send_pending();
        }
    }

    fn apply(&mut self, changed: Changed) {
        let change = serde_json::from_value(changed.body).unwrap();
        Sheet::apply(&mut self.model, change, &[], &mut Assets::default()).unwrap();
        self.rev = changed.rev;
    }

    fn receive(&mut self) {
        match self.inbox.pop_front() {
            Some(ToClient::Joined {
                epoch,
                rev,
                seq,
                catchup,
                ..
            }) => {
                self.epoch = epoch;
                match catchup {
                    Catchup::Snapshot { snapshot } => {
                        self.model = serde_json::from_value(snapshot).unwrap();
                        self.rev = rev;
                    }
                    Catchup::Missed { changes } => {
                        changes.into_iter().for_each(|changed| self.apply(changed));
                    }
                }
                if seq == Some(self.seq) {
                    self.pending = None;
                }
                self.send_pending();
            }
            Some(ToClient::Changed(changed)) => {
                if changed.client == self.name {
                    self.pending = None;
                }
                self.apply(changed);
            }
            Some(ToClient::Refused { reason, .. }) => {
                assert_eq!(reason, RefusedReason::Behind);
                self.send_pending();
            }
            _ => {}
        }
        self.send_next();
    }
}

/// Three clients, their links, the journal and the file on the disk.
struct World {
    document: Document<Sheet>,
    views: [View; 3],
    records: Vec<Vec<u8>>,
    saved: Vec<Rev>,
    disk: Vec<u8>,
    pipes: PipeId,
    made: Vec<Change>,
    seed: u64,
}

impl World {
    fn new(seed: u64) -> Self {
        let mut world = Self {
            document: Document::open(empty_file(), 1, HashMap::new()).unwrap(),
            views: ["ana", "ben", "cem"].map(|name| View {
                name: name.to_owned(),
                ..View::default()
            }),
            records: Vec::new(),
            saved: Vec::new(),
            disk: empty_file(),
            pipes: 0,
            made: Vec::new(),
            seed,
        };
        (0..3).for_each(|view| world.connect(view));
        world
    }

    fn random(&mut self, below: usize) -> usize {
        self.seed = (self.seed.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1);
        usize::try_from(self.seed >> 33).unwrap() % below
    }

    fn run(&mut self, effects: Vec<Effect>) {
        for view in &mut self.views {
            if let Some(pipe) = view.pipe {
                view.inbox.extend(heard(pipe, &effects));
            }
        }
        for effect in effects {
            match effect {
                Effect::Append(record) => self.records.push(record),
                Effect::Write { rev, file } => {
                    self.disk = file;
                    self.saved.push(rev);
                    let effects = self.document.step(Input::Saved { rev });
                    self.run(effects);
                }
                _ => {}
            }
        }
    }

    fn connect(&mut self, view: usize) {
        self.pipes += 1;
        let view = &mut self.views[view];
        view.pipe = Some(self.pipes);
        view.outbox
            .push_back(join(CONTRACT, &view.name, view.epoch, view.rev));
        self.document.step(connected(self.pipes, &view.name));
    }

    fn cut(&mut self, view: usize) {
        let view = &mut self.views[view];
        view.inbox.clear();
        view.outbox.clear();
        if let Some(pipe) = view.pipe.take() {
            let effects = self.document.step(Input::Left { pipe });
            self.run(effects);
        }
    }

    fn edit(&mut self, view: usize) {
        let value = self.made.len().to_string();
        let change = if self.random(3) == 0 {
            let lines = self.views[view].model.lines.len();
            Change::Insert(self.random(lines + 1), value)
        } else {
            set(&format!("k{}", self.random(5)), &value)
        };
        self.made.push(change.clone());
        self.views[view].queued.push_back(change);
        self.views[view].send_next();
    }

    fn deliver(&mut self, view: usize) {
        let View { pipe, outbox, .. } = &mut self.views[view];
        if let (Some(pipe), Some(message)) = (*pipe, outbox.pop_front()) {
            let effects = send(&mut self.document, pipe, &message);
            self.run(effects);
        }
    }

    fn save(&mut self) {
        let effects = self.document.save(&self.disk);
        self.run(effects);
    }

    fn restart(&mut self) {
        (0..3).for_each(|view| self.cut(view));
        let restored = Restored {
            epoch: 1,
            saved: self.saved.clone(),
            ..Restored::default()
        };
        self.document = Document::restore(empty_file(), restored, &self.records).unwrap();
    }

    fn write_outside(&mut self) {
        let mut model: Model = serde_json::from_slice(&self.disk).unwrap();
        let value = self.random(1000).to_string();
        model.cells.insert(format!("out{}", self.random(3)), value);
        self.disk = serde_json::to_vec(&model).unwrap();
        let effects = self.document.step(Input::FileChanged {
            file: self.disk.clone(),
            writer: "script".to_owned(),
            whole: false,
        });
        self.run(effects);
    }

    fn settle(&mut self) {
        for view in 0..3 {
            if self.views[view].pipe.is_none() {
                self.connect(view);
            }
        }
        for _ in 0..10_000 {
            for view in 0..3 {
                self.deliver(view);
                self.views[view].receive();
            }
        }
    }
}

#[test]
fn every_view_ends_equal_and_each_edit_counts_once_whatever_happens_between() {
    for seed in 1..=60 {
        let mut world = World::new(seed);
        for _ in 0..200 {
            let view = world.random(3);
            match world.random(100) {
                0..30 => world.edit(view),
                30..55 => world.deliver(view),
                55..85 => world.views[view].receive(),
                85..90 => world.cut(view),
                90..95 if world.views[view].pipe.is_none() => world.connect(view),
                95 | 96 => world.save(),
                97 => world.restart(),
                98.. => world.write_outside(),
                _ => {}
            }
        }
        world.settle();
        let mut taken = Vec::new();
        for (record, rev) in world.records.iter().zip(1..) {
            let changed: Changed = serde_json::from_slice(journal_parts(record).0).unwrap();
            assert_eq!(changed.rev, rev, "seed {seed}");
            if changed.seq > 0 {
                taken.push(serde_json::from_value::<Change>(changed.body).unwrap());
            }
        }
        taken.sort_unstable();
        world.made.sort_unstable();
        assert_eq!(taken, world.made, "seed {seed}");
        for view in &world.views {
            assert_eq!(&view.model, world.document.model(), "seed {seed}");
            assert_eq!(view.rev, world.document.rev(), "seed {seed}");
        }
    }
}

#[test]
fn a_change_counts_once_and_only_for_what_its_writer_saw() {
    let mut document = shared();
    let first = change(1, 0, &Change::Insert(0, "one".to_owned()));
    send(&mut document, 1, &first);
    assert!(send(&mut document, 1, &first).is_empty());
    let second = Change::Insert(0, "two".to_owned());
    let late = send(&mut document, 2, &change(1, 0, &second));
    assert!(matches!(
        heard(2, &late)[..],
        [ToClient::Refused {
            seq: 1,
            reason: RefusedReason::Behind,
            ..
        }]
    ));
    send(&mut document, 2, &change(1, 1, &second));
    assert_eq!(document.model().lines, ["two", "one"]);
    // A cell is the same one wherever it stands.
    send(&mut document, 1, &change(2, 0, &set("a1", "x")));
    assert_eq!(document.model().cells["a1"], "x");
}

#[test]
fn a_write_from_outside_says_what_the_program_had_read_also_after_a_reconnection() {
    let mut document = shared();
    send(&mut document, 1, &change(1, 0, &set("a1", "saved")));
    let saved = document.save(&empty_file());
    let [Effect::Write { rev: 1, file }] = &saved[..] else {
        panic!("{saved:?}");
    };
    document.step(Input::Saved { rev: 1 });
    send(&mut document, 1, &change(2, 1, &set("b1", "not saved")));
    let mut theirs: Model = serde_json::from_slice(file).unwrap();
    theirs.cells.insert("c1".to_owned(), "theirs".to_owned());
    let written = document.step(Input::FileChanged {
        file: serde_json::to_vec(&theirs).unwrap(),
        writer: "script".to_owned(),
        whole: false,
    });
    let told = json!(heard(2, &written)[0]);
    assert_eq!((&told["rev"], &told["read"]), (&json!(3), &json!(1)));
    document.step(connected(3, "cem"));
    let joined = send(&mut document, 3, &join(CONTRACT, "cem", 1, 1));
    let [
        ToClient::Joined {
            catchup: Catchup::Missed { changes },
            ..
        },
    ] = &heard(3, &joined)[..]
    else {
        panic!("{joined:?}");
    };
    let read: Vec<_> = changes
        .iter()
        .map(|changed| json!(changed)["read"].clone())
        .collect();
    assert_eq!(read, [Value::Null, json!(1)]);
}

#[test]
fn a_client_of_another_version_cannot_join_and_a_pipe_stays_with_its_client() {
    let mut document = shared();
    for (pipe, contract, reason) in [
        (3, CONTRACT - 1, ClosedReason::ClientOutdated),
        (4, CONTRACT + 1, ClosedReason::HostOutdated),
    ] {
        document.step(connected(pipe, "cem"));
        let effects = send(&mut document, pipe, &join(contract, "cem", 0, 0));
        assert_eq!(heard(pipe, &effects), [ToClient::Closed { reason }]);
        assert!(effects.contains(&Effect::Drop { pipe }));
    }
    let again = send(&mut document, 1, &join(CONTRACT, "ana", 0, 0));
    assert!(matches!(heard(1, &again)[..], [ToClient::Joined { .. }]));
    let other = send(&mut document, 1, &join(CONTRACT, "ben", 0, 0));
    assert_eq!(other, [Effect::Drop { pipe: 1 }]);
}

#[test]
fn nothing_from_before_a_redaction_reaches_a_client_or_comes_back() {
    let mut document = shared();
    let effects = send(&mut document, 1, &change(1, 0, &Change::Seal));
    let [Effect::Append(record), ..] = &effects[..] else {
        panic!("no record");
    };
    let restored = Restored {
        epoch: 1,
        ..Restored::default()
    };
    let restarted =
        Document::<Sheet>::restore(empty_file(), restored, std::slice::from_ref(record)).unwrap();
    assert!(restarted.needs_seal());
    document.step(connected(3, "late"));
    let joined = send(&mut document, 3, &join(CONTRACT, "late", 1, 0));
    assert!(matches!(
        heard(3, &joined)[..],
        [ToClient::Joined {
            catchup: Catchup::Snapshot { .. },
            ..
        }]
    ));
    for rebased in [false, true] {
        if rebased {
            document.step(Input::Saved { rev: 1 });
            document.step(Input::Rebased {
                file: empty_file(),
                epoch: 2,
            });
        }
        assert_eq!(document.needs_seal(), !rebased);
        let stale = send(&mut document, 2, &change(1, 0, &set("a1", "stale")));
        assert!(matches!(
            heard(2, &stale)[..],
            [ToClient::Refused {
                reason: RefusedReason::Invalid,
                ..
            }]
        ));
    }
    send(&mut document, 2, &change(1, 1, &set("a1", "fresh")));
    assert_eq!(document.model().cells["a1"], "fresh");
}

#[test]
fn a_journal_with_a_gap_or_an_impossible_save_is_not_replayed() {
    let restore = |revisions: &[Rev], saved| {
        let record = |rev: &Rev| {
            let changed = Changed {
                rev: *rev,
                author: "Ana".to_owned(),
                client: "ana".to_owned(),
                seq: *rev,
                body: json!(set("a1", "edited")),
                read: None,
            };
            serde_json::to_vec(&changed).unwrap()
        };
        let restored = Restored {
            epoch: 2,
            first_rev: 7,
            saved,
            ..Restored::default()
        };
        let records: Vec<_> = revisions.iter().map(record).collect();
        Document::<Sheet>::restore(empty_file(), restored, &records)
    };
    let good = restore(&[8, 9], vec![8]).unwrap();
    assert_eq!(good.model().cells["a1"], "edited");
    assert_eq!((good.rev(), good.saved_rev()), (9, 8));
    assert!(restore(&[9], vec![]).is_err());
    assert!(restore(&[8, 8], vec![]).is_err());
    assert!(restore(&[8], vec![9]).is_err());
    assert!(restore(&[8, 9], vec![9, 8]).is_err());
}
