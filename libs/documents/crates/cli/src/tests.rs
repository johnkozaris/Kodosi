use std::path::PathBuf;

use documents::{Documents, Viewer};
use serde_json::{Value, json};

use crate::{
    Agents, ApplyArguments, Command, Failed, FileArguments, NewArguments, ReadArguments, formats,
};

struct Rig {
    folder: tempfile::TempDir,
    file: PathBuf,
    agents: Agents,
}

fn rig(text: &str) -> Rig {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("notes.txt");
    std::fs::write(&file, text).unwrap();
    let agents = Agents::new(Documents::new(folder.path().join("state"), formats()));
    Rig {
        folder,
        file,
        agents,
    }
}

fn agent(name: &str) -> Viewer {
    Viewer {
        id: name.to_owned(),
        name: name.to_owned(),
        can_edit: true,
    }
}

impl Rig {
    async fn run(&self, agent: &Viewer, command: Command) -> Result<Value, Failed> {
        let text = self.agents.run(agent, command).await?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn read(&self, agent: &Viewer, place: Option<&str>) -> Value {
        let arguments = ReadArguments {
            file: self.file.clone(),
            place: place.map(str::to_owned),
        };
        self.run(agent, Command::Read(arguments)).await.unwrap()
    }

    async fn apply(&self, agent: &Viewer, read: &Value, op: Value) -> Result<Value, Failed> {
        let arguments = ApplyArguments {
            file: self.file.clone(),
            ops: op.to_string(),
            base: read["rev"].as_str().unwrap().to_owned(),
            track: false,
        };
        self.run(agent, Command::Apply(arguments)).await
    }
}

fn zero_on_top() -> Value {
    json!({ "op": "insertLines", "text": "zero", "after": 0 })
}

fn without_line(line: usize) -> Value {
    json!({ "op": "deleteLines", "from": line })
}

#[tokio::test]
async fn an_agent_hears_its_own_answer_and_a_late_edit_of_a_line_is_refused() {
    let rig = rig("one\ntwo\n");
    let (ana, ben) = (agent("ana"), agent("ben"));
    let read = rig.read(&ana, None).await;
    rig.apply(&ben, &read, zero_on_top()).await.unwrap();
    let late = rig.apply(&ana, &read, without_line(2)).await;
    assert!(
        matches!(&late, Err(Failed::Refused(detail)) if detail.contains("ben")),
        "{late:?}"
    );
}

#[tokio::test]
async fn a_revision_of_an_earlier_opening_is_refused() {
    let mut rig = rig("old\n");
    let ana = agent("ana");
    let read = rig.read(&ana, None).await;
    rig.agents.documents.close().await;
    std::fs::write(&rig.file, "replacement\n").unwrap();
    rig.agents = Agents::new(Documents::new(rig.folder.path().join("state"), formats()));
    let edit = rig.apply(&ana, &read, without_line(1)).await;
    rig.agents.documents.close().await;
    assert!(matches!(edit, Err(Failed::Refused(_))), "{edit:?}");
    assert_eq!(std::fs::read_to_string(rig.file).unwrap(), "replacement\n");
}

#[tokio::test]
async fn an_agent_finds_the_line_that_someone_points_at_after_lines_moved() {
    let rig = rig("🌍\nsecond 🎵\nthird");
    let (ana, ben) = (agent("ana"), agent("ben"));
    let read = rig.read(&ana, Some("2")).await;
    rig.apply(&ben, &read, zero_on_top()).await.unwrap();
    let file = rig.file.clone();
    let asked = Command::Selection(FileArguments { file });
    let answer = rig.run(&ben, asked).await.unwrap();
    assert_eq!(
        answer["people"][0]["place"],
        json!({ "lines": "3", "column": 1, "selected": "second 🎵" })
    );
}

#[tokio::test]
async fn an_agent_that_may_only_read_cannot_go_on_editing() {
    let rig = rig("one\n");
    let mut ana = agent("ana");
    rig.read(&ana, None).await;
    ana.can_edit = false;
    let read = rig.read(&ana, None).await;
    assert_eq!(read["readOnly"], true);
    let edit = rig.apply(&ana, &read, without_line(1)).await;
    assert!(
        matches!(&edit, Err(Failed::Refused(detail)) if detail.contains("only read")),
        "{edit:?}"
    );
}

#[tokio::test]
async fn a_new_document_never_takes_the_place_of_a_file() {
    let rig = rig("First writer");
    let file = rig.folder.path().join("result.docx");
    let new = Command::New(NewArguments {
        file: file.clone(),
        from: Some(rig.file.clone()),
    });
    rig.run(&agent("ana"), new.clone()).await.unwrap();
    let first = std::fs::read(&file).unwrap();
    assert!(rig.run(&agent("ben"), new).await.is_err());
    // The file can also appear after the first look.
    let late = documents::publish_new(&file, b"second", None).unwrap_err();
    assert_eq!(late.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(&file).unwrap(), first);
}
