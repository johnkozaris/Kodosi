use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    pin::pin,
    time::Duration,
};

use document::{
    Assets, CONTRACT, Catchup, ClosedReason, Format, Frame, Live, Ordered, Refused, Restored, Rev,
    Seq, ToClient, ToDocument, Unreadable, Unwritable, Viewer, contract,
};
use documents::{Documents, Formats, Opener, Pipe};
use serde_json::{Value, json};
use tokio::sync::mpsc;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
type Model = BTreeMap<String, String>;

/// A file with keys and values.
struct Notes;

impl Format for Notes {
    type Model = Model;
    type Change = (String, String);
    type Part = Value;

    fn read(file: &[u8], _assets: &mut Assets) -> Result<Model, Unreadable> {
        serde_json::from_slice(file).map_err(|error| Unreadable(error.to_string()))
    }

    fn snapshot(model: &Model) -> Value {
        json!(model)
    }

    fn apply(
        model: &mut Model,
        change: (String, String),
        _since: &[Ordered<(String, String)>],
        _assets: &mut Assets,
    ) -> Result<(String, String), Refused> {
        model.insert(change.0.clone(), change.1.clone());
        Ok(change)
    }

    fn compare(from: &Model, to: &Model) -> Vec<(String, String)> {
        let mut changed = to.clone();
        changed.retain(|key, value| from.get(key) != Some(value));
        changed.into_iter().collect()
    }

    fn can_merge(
        _base: &Model,
        _live: &Model,
        _outside: &Model,
        changes: &[Self::Change],
        since: &[Ordered<Self::Change>],
    ) -> bool {
        let mut here = since.iter().filter(|ordered| !ordered.from_file());
        !here.any(|ordered| changes.iter().any(|(key, _)| *key == ordered.change.0))
    }

    fn write(
        model: &Model,
        _file: &[u8],
        _since: &[Ordered<Self::Change>],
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

    fn seals(change: &(String, String)) -> bool {
        change.0 == "redacted"
    }
}

struct Rig {
    _folder: tempfile::TempDir,
    state: PathBuf,
    file: PathBuf,
}

impl Rig {
    fn new(file: &str) -> TestResult<Self> {
        let folder = tempfile::tempdir()?;
        let rig = Self {
            state: folder.path().join("state"),
            file: folder.path().join("a.notes"),
            _folder: folder,
        };
        rig.write(file)?;
        Ok(rig)
    }

    fn documents(&self) -> Documents {
        Documents::new(&self.state, Formats::default().with("notes", Notes))
    }

    fn write(&self, file: &str) -> std::io::Result<()> {
        std::fs::write(&self.file, file)
    }

    fn holds(&self, expected: Value) -> TestResult {
        let file: Value = serde_json::from_slice(&std::fs::read(&self.file)?)?;
        assert_eq!(file, expected);
        Ok(())
    }

    /// A file of the only journal.
    fn journal(&self, name: &str) -> TestResult<PathBuf> {
        let mut entries = std::fs::read_dir(&self.state)?.flatten();
        let journal = entries.find(|entry| entry.path().is_dir());
        Ok(journal.ok_or("no journal")?.path().join(name))
    }
}

/// One life of the host. What still runs when it ends is cut off, as in a crash.
fn life(work: impl Future<Output = TestResult>) -> TestResult {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()?
        .block_on(work)
}

fn viewer(name: &str) -> Viewer {
    Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    }
}

struct Client {
    pipe: Pipe,
    name: String,
    rev: Rev,
    seq: Seq,
}

impl Client {
    async fn join(documents: &Documents, file: &Path, name: &str) -> TestResult<(Self, ToClient)> {
        let mut client = Self {
            pipe: documents.open(file, viewer(name)).await?,
            name: name.to_owned(),
            rev: 0,
            seq: 0,
        };
        client.ask().await?;
        let joined = client.next().await?;
        assert!(matches!(joined, ToClient::Joined { .. }), "{joined:?}");
        Ok((client, joined))
    }

    async fn ask(&self) -> TestResult {
        let join = ToDocument::Join {
            contract: CONTRACT,
            client: self.name.clone(),
            epoch: 0,
            rev: 0,
            fresh: true,
        };
        Ok(self.pipe.send(contract::encode_message(&join)).await?)
    }

    async fn next(&mut self) -> TestResult<ToClient> {
        let frame = tokio::time::timeout(Duration::from_secs(10), self.pipe.receive());
        let frame = frame.await?.ok_or("the document closed")?;
        let Frame::Message(message) = contract::decode(&frame)? else {
            return Err("no message".into());
        };
        if let ToClient::Joined { rev, .. } | ToClient::Saved { rev, .. } = &message {
            self.rev = self.rev.max(*rev);
        }
        Ok(message)
    }

    async fn send(&mut self, key: &str, value: &str) -> TestResult {
        self.seq += 1;
        let change = ToDocument::Change {
            seq: self.seq,
            base: self.rev,
            body: json!([key, value]),
        };
        Ok(self.pipe.send(contract::encode_message(&change)).await?)
    }

    /// Sets a value and waits for the answer.
    async fn set(&mut self, key: &str, value: &str) -> TestResult {
        self.send(key, value).await?;
        loop {
            match self.next().await? {
                ToClient::Changed(changed) if changed.client == self.name => {
                    self.rev = changed.rev;
                    return Ok(());
                }
                ToClient::Closed { reason } => return Err(format!("{reason:?}").into()),
                _ => {}
            }
        }
    }

    async fn tell(&self, message: &Value) -> TestResult {
        Ok(self.pipe.send(contract::encode_message(message)).await?)
    }

    /// The next message in which this field says this, as the page gets it.
    async fn hears(&mut self, field: &str, says: Value) -> TestResult<Value> {
        loop {
            let message = json!(self.next().await?);
            if message[field] == says {
                return Ok(message);
            }
        }
    }

    /// Waits until the document says whether it is saved.
    async fn saved(&mut self) -> TestResult<bool> {
        loop {
            if let ToClient::Saved { waits, .. } = self.next().await? {
                return Ok(!waits);
            }
        }
    }
}

/// The document as a client that joins gets it.
fn shown(joined: &ToClient) -> &Value {
    match joined {
        ToClient::Joined {
            catchup: Catchup::Snapshot { snapshot },
            ..
        } => snapshot,
        _ => panic!("{joined:?}"),
    }
}

#[test]
fn a_change_with_an_answer_survives_a_crash_and_a_journal_that_cannot_be_replayed() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        ana.set("a1", "kept").await
    })?;
    rig.holds(json!({}))?;
    let records = rig.journal("records")?;
    let whole = std::fs::read(&records)?;
    let mut broken = whole.clone();
    let rev = br#""rev":1"#;
    let at = broken.windows(rev.len()).position(|part| part == rev);
    broken[at.ok_or("no revision")? + rev.len() - 1] = b'2';
    broken.extend([0, 0]);
    std::fs::write(&records, &broken)?;
    for name in ["ana", "ben"] {
        life(async {
            let documents = rig.documents();
            let (mut reader, joined) = Client::join(&documents, &rig.file, name).await?;
            assert!(matches!(
                joined,
                ToClient::Joined {
                    can_edit: false,
                    recovery: true,
                    rev: 0,
                    ..
                }
            ));
            reader.send("a1", "replacement").await?;
            assert!(matches!(reader.next().await?, ToClient::Refused { .. }));
            documents.close().await;
            Ok(())
        })?;
        assert_eq!(std::fs::read(&records)?, broken);
        rig.holds(json!({}))?;
    }
    std::fs::write(&records, whole)?;
    life(async {
        let documents = rig.documents();
        let (_ben, joined) = Client::join(&documents, &rig.file, "ben").await?;
        assert!(matches!(joined, ToClient::Joined { rev: 1, .. }));
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "a1": "kept" }))
}

#[test]
fn a_close_saves_and_keeps_only_what_each_client_sent() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        ana.set("a1", "x").await?;
        documents.close().await;
        rig.holds(json!({ "a1": "x" }))?;
        let left = std::fs::read_dir(&rig.state)?.flatten();
        assert_eq!(
            left.map(|entry| entry.file_name()).collect::<Vec<_>>(),
            ["taken.json"]
        );
        let (_ana, joined) = Client::join(&rig.documents(), &rig.file, "ana").await?;
        assert!(matches!(joined, ToClient::Joined { seq: Some(1), .. }));
        Ok(())
    })
}

#[test]
fn changes_that_were_sent_before_the_link_ended_are_in_the_file() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        for number in 1..=100 {
            ana.send("last", &number.to_string()).await?;
        }
        drop(ana);
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "last": "100" }))
}

#[test]
fn a_change_that_no_journal_can_take_gets_no_answer() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let (mut ana, _) = Client::join(&rig.documents(), &rig.file, "ana").await?;
        assert!(!rig.state.exists());
        std::fs::write(&rig.state, b"occupied")?;
        ana.send("a1", "pending").await?;
        assert!(matches!(
            ana.next().await?,
            ToClient::Closed {
                reason: ClosedReason::Failed
            }
        ));
        Ok(())
    })?;
    rig.holds(json!({}))
}

#[test]
fn a_close_keeps_an_edit_whatever_another_program_did_to_the_file() -> TestResult {
    let close_after = |rig: &Rig, saved, other: &dyn Fn() -> std::io::Result<()>| {
        life(async {
            let documents = rig.documents();
            let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
            ana.set("a1", "edited").await?;
            if saved {
                assert!(ana.saved().await?);
            }
            other()?;
            documents.close().await;
            Ok(())
        })
    };
    let set_modified = |file: &Path, like: &std::fs::Metadata| {
        let file = std::fs::File::options().write(true).open(file)?;
        file.set_modified(like.modified()?)
    };
    let old = r#"{"a1":"old","b1":"old"}"#;
    let new = r#"{"a1":"old","b1":"new"}"#;

    // The old file came back.
    let rig = Rig::new(old)?;
    close_after(&rig, true, &|| rig.write(old))?;
    rig.holds(json!({ "a1": "edited", "b1": "old" }))?;

    // A new file of the same size and age took its place.
    let rig = Rig::new(old)?;
    close_after(&rig, false, &|| {
        let other = rig.file.with_file_name("other");
        std::fs::write(&other, new)?;
        set_modified(&other, &std::fs::metadata(&rig.file)?)?;
        std::fs::rename(other, &rig.file)
    })?;
    rig.holds(json!({ "a1": "edited", "b1": "new" }))?;

    // The program had not finished its file, and does so in the next life.
    let rig = Rig::new(old)?;
    let unfinished = "?".repeat(new.len());
    close_after(&rig, false, &|| rig.write(&unfinished))?;
    assert_eq!(std::fs::read_to_string(&rig.file)?, unfinished);
    life(async {
        let documents = rig.documents();
        let (mut ben, _) = Client::join(&documents, &rig.file, "ben").await?;
        assert!(!ben.saved().await?);
        let before = std::fs::metadata(&rig.file)?;
        rig.write(new)?;
        set_modified(&rig.file, &before)?;
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "a1": "edited", "b1": "new" }))
}

#[test]
fn someone_chooses_when_another_program_wrote_over_an_edit_and_neither_version_is_lost()
-> TestResult {
    let ours = json!({ "a1": "from ana", "b1": "old" });
    let theirs = json!({ "a1": "from script", "b1": "new" });
    for (mine, restart) in [(false, false), (true, false), (false, true), (true, true)] {
        let rig = Rig::new(r#"{"a1":"old","b1":"old"}"#)?;
        let choose = async |client: &mut Client| -> TestResult {
            assert_eq!(client.hears("asks", json!(true)).await?["waits"], true);
            let choice = json!({ "type": "settle", "mine": mine });
            client.tell(&choice).await?;
            let copied = json!({ "type": "copied", "name": "a 2.notes", "mine": mine });
            assert_eq!(client.hears("type", json!("copied")).await?, copied);
            Ok(())
        };
        life(async {
            let documents = rig.documents();
            let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
            ana.set("a1", "from ana").await?;
            rig.write(&theirs.to_string())?;
            if restart {
                ana.hears("asks", json!(true)).await?;
            } else {
                choose(&mut ana).await?;
            }
            documents.close().await;
            Ok(())
        })?;
        if restart {
            rig.holds(theirs.clone())?;
            life(async {
                let documents = rig.documents();
                let (mut ben, joined) = Client::join(&documents, &rig.file, "ben").await?;
                assert_eq!(*shown(&joined), ours);
                choose(&mut ben).await?;
                documents.close().await;
                Ok(())
            })?;
        }
        let (file, copy) = if mine {
            (&ours, &theirs)
        } else {
            (&theirs, &ours)
        };
        rig.holds(file.clone())?;
        let beside = std::fs::read(rig.file.with_file_name("a 2.notes"))?;
        assert_eq!(serde_json::from_slice::<Value>(&beside)?, *copy);
        life(async {
            let documents = rig.documents();
            let (_cem, joined) = Client::join(&documents, &rig.file, "cem").await?;
            assert_eq!(shown(&joined), file);
            documents.close().await;
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn a_file_that_a_program_has_not_finished_asks_nobody() -> TestResult {
    let rig = Rig::new(r#"{"a1":"old"}"#)?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        ana.set("a1", "from ana").await?;
        rig.write("unfinished")?;
        assert_eq!(ana.hears("waits", json!(true)).await?["asks"], false);
        // The same words from both sides are nothing to choose from.
        rig.write(r#"{"a1":"from ana"}"#)?;
        assert_eq!(ana.hears("waits", json!(false)).await?["asks"], false);
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "a1": "from ana" }))
}

#[test]
fn a_write_of_another_program_reaches_everyone_who_has_the_file_open() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        // Ben names the same file otherwise.
        let folder = rig.file.with_file_name("folder");
        std::fs::create_dir(&folder)?;
        let same = folder.join("../a.notes");
        let (mut ben, _) = Client::join(&documents, &same, "ben").await?;
        ana.set("a1", "from ana").await?;
        assert!(matches!(ben.next().await?, ToClient::Changed(_)));
        rig.write(r#"{"b1":"from script"}"#)?;
        let written = ben.next().await?;
        assert!(
            matches!(&written, ToClient::Changed(changed) if changed.author == "Another program"),
            "{written:?}"
        );
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "a1": "from ana", "b1": "from script" }))
}

#[test]
fn a_file_made_again_after_its_removal_opens_with_the_edits_that_waited() -> TestResult {
    let rig = Rig::new("{}")?;
    let both = json!({ "a1": "from ana", "b1": "from script" });
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        ana.set("a1", "from ana").await?;
        std::fs::remove_file(&rig.file)?;
        assert!(matches!(
            ana.next().await?,
            ToClient::Closed {
                reason: ClosedReason::Removed
            }
        ));
        rig.write(r#"{"b1":"from script"}"#)?;
        let (ben, cem) = tokio::try_join!(
            Client::join(&documents, &rig.file, "ben"),
            Client::join(&documents, &rig.file, "cem"),
        )?;
        for (_, joined) in [&ben, &cem] {
            assert_eq!(*shown(joined), both);
        }
        documents.close().await;
        Ok(())
    })?;
    rig.holds(both.clone())
}

#[test]
fn a_redaction_that_is_in_the_file_leaves_nothing_in_the_journal() -> TestResult {
    let private = r#"{"redacted":"private"}"#;
    let rig = Rig::new(private)?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        rig.write("unfinished")?;
        ana.set("redacted", "removed").await?;
        assert!(!ana.saved().await?);
        documents.close().await;
        Ok(())
    })?;
    let original = rig.journal("original")?;
    let mut records = std::fs::read(rig.journal("records")?)?;
    // The save of revision 1 is written down, but the life ended before the journal started anew.
    records.extend([&[1, 0, 0, 0, 40][..], &1_u64.to_be_bytes(), &[7; 32]].concat());
    std::fs::write(rig.journal("records")?, records)?;
    life(async {
        let documents = rig.documents();
        let (mut ben, joined) = Client::join(&documents, &rig.file, "ben").await?;
        assert!(matches!(joined, ToClient::Joined { rev: 1, .. }));
        assert_eq!(*shown(&joined), json!({ "redacted": "removed" }));
        // The journal still needs it, to tell what the program changes when it finishes its file.
        assert_eq!(std::fs::read_to_string(&original)?, private);
        rig.write(private)?;
        assert!(ben.saved().await?);
        ben.set("b1", "after").await?;
        assert_eq!(
            std::fs::read_to_string(&original)?,
            r#"{"redacted":"removed"}"#
        );
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "redacted": "removed", "b1": "after" }))
}

#[test]
fn a_reader_that_does_not_read_loses_its_link_and_editing_goes_on() -> TestResult {
    let rig = Rig::new("{}")?;
    life(async {
        let documents = rig.documents();
        let (mut ana, _) = Client::join(&documents, &rig.file, "ana").await?;
        let (greedy, _) = Client::join(&documents, &rig.file, "greedy").await?;
        for _ in 0..512 {
            greedy.ask().await?;
        }
        ana.set("title", "kept").await?;
        assert!(greedy.pipe.is_closed());
        let (slow, _) = Client::join(&documents, &rig.file, "slow").await?;
        let mut bytes = vec![0; 1024 * 1024];
        let mut changes = 0;
        while !slow.pipe.is_closed() {
            changes += 1;
            assert!(changes < 20, "too much waits for a reader");
            getrandom::fill(&mut bytes)?;
            let noise = bytes.iter().map(|byte| char::from(b'0' + byte % 64));
            ana.set("noise", &noise.collect::<String>()).await?;
        }
        ana.set("noise", "gone").await?;
        documents.close().await;
        Ok(())
    })?;
    rig.holds(json!({ "title": "kept", "noise": "gone" }))
}

/// Opens a file only when the test lets it.
struct Held(mpsc::UnboundedSender<std::sync::mpsc::Sender<()>>);

impl Opener for Held {
    fn opens(&self, _file: &[u8]) -> bool {
        true
    }

    fn open(
        &self,
        file: Vec<u8>,
        epoch: u64,
        taken: HashMap<String, Seq>,
    ) -> Result<Box<dyn Live>, Unreadable> {
        let stopped = |_| Unreadable("the test stopped".to_owned());
        let (resume, wait) = std::sync::mpsc::channel();
        self.0.send(resume).map_err(|_| stopped(()))?;
        wait.recv().map_err(|_| stopped(()))?;
        Opener::open(&Notes, file, epoch, taken)
    }

    fn restore(
        &self,
        original: Vec<u8>,
        restored: Restored,
        records: &[Vec<u8>],
    ) -> Result<Box<dyn Live>, Unreadable> {
        Opener::restore(&Notes, original, restored, records)
    }
}

#[tokio::test]
async fn a_close_waits_for_a_file_that_still_opens() -> TestResult {
    let rig = Rig::new("{}")?;
    let documents = rig.documents();
    let (opened, ()) = tokio::join!(
        biased;
        documents.open(&rig.file, viewer("ana")),
        documents.close(),
    );
    assert!(opened?.is_closed());

    let (held, mut opening) = mpsc::unbounded_channel();
    let formats = Formats::default().with("notes", Held(held));
    let documents = Documents::new(&rig.state, formats.with("other", Notes));
    let asked = tokio::spawn({
        let (documents, file) = (documents.clone(), rig.file.clone());
        async move { documents.open(&file, viewer("ana")).await }
    });
    let resume = opening.recv().await.ok_or("nothing opens")?;
    let other = rig.file.with_extension("other");
    std::fs::write(&other, b"{}")?;
    tokio::select! {
        biased;
        () = documents.close_for_removal(&rig.file) => return Err("it did not wait".into()),
        opened = documents.open(&other, viewer("bea")) => drop(opened?),
    }
    asked.abort();
    assert!(asked.await.is_err_and(|error| error.is_cancelled()));
    let mut close = pin!(documents.close());
    tokio::select! {
        biased;
        () = &mut close => return Err("it did not wait".into()),
        () = std::future::ready(()) => {}
    }
    resume.send(())?;
    close.await;
    assert!(!rig.state.exists());
    Ok(())
}
