use std::{
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use serde_json::json;

use super::*;

fn id(index: u128) -> String {
    uuid::Uuid::from_u128(index).to_string()
}

struct Home {
    root: tempfile::TempDir,
    folder: PathBuf,
}

impl Home {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = kodosi_os::fs::canonicalize(root.path())
            .unwrap()
            .join("project");
        fs::create_dir(&folder).unwrap();
        Self { root, folder }
    }

    fn state(&self, provider: Provider) -> PathBuf {
        self.root.path().join(match provider {
            Provider::Claude => ".claude",
            Provider::Codex => ".codex",
            Provider::Copilot => ".copilot",
        })
    }

    /// The agents of this home, found through its `sh`. Without one they have their usual folders.
    fn launcher(&self) -> Launcher {
        let root = self.root.path();
        Launcher::load(root, root, &root.join("sh"), false)
    }

    fn claude(&self, directory: &Path, index: u128, records: &str) -> PathBuf {
        let project = self
            .state(Provider::Claude)
            .join("projects")
            .join(claude::folder_of(directory).unwrap());
        fs::create_dir_all(&project).unwrap();
        let path = project.join(format!("{}.jsonl", id(index)));
        let first = json!({"type": "system", "cwd": directory});
        fs::write(&path, format!("{first}\n{records}")).unwrap();
        path
    }

    fn copilot(&self, index: u128) -> PathBuf {
        let root = self.state(Provider::Copilot);
        let session = root.join("session-state").join(id(index));
        fs::create_dir_all(&session).unwrap();
        let path = session.join("events.jsonl");
        let start = json!({"type": "session.start", "data": {"context": {"cwd": self.folder}}});
        let said = r#"{"type":"user.message","data":{"content":"hello"}}"#;
        fs::write(&path, format!("{start}\n{said}\n")).unwrap();
        let index_file = Connection::open(root.join("session-store.db")).unwrap();
        index_file.execute_batch("CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, cwd TEXT, summary TEXT, created_at TEXT, updated_at TEXT);").unwrap();
        index_file
            .execute(
                "INSERT INTO sessions VALUES (?1, ?2, 'Example', '2026-09-11', '2026-09-11')",
                [&id(index), self.folder.to_str().unwrap()],
            )
            .unwrap();
        path
    }

    /// Puts a `codex` on the path of the shell that gives these answers.
    #[cfg(unix)]
    fn codex(&self, answers: [(&str, serde_json::Value); 3]) {
        let root = self.root.path();
        let program = |name: &str, script: &str| {
            let script = format!("#!/bin/sh\n{script}\n");
            kodosi_os::process::write_program(&root.join(name), &script).unwrap();
        };
        let mut cases = r#"*'"initialize"'*) echo '{"id":0,"result":{}}';;"#.to_owned();
        for (at, (method, result)) in answers.into_iter().enumerate() {
            let file = root.join(format!("answer-{at}"));
            fs::write(&file, format!("{}\n", json!({"id": 1, "result": result}))).unwrap();
            cases += &format!(r#" *'"{method}"'*) /bin/cat '{}';;"#, file.display());
        }
        let answer = format!(r#"while read -r line; do case "$line" in {cases} esac; done"#);
        program("codex", &answer);
        let path = root.display();
        let facts = format!(r"printf '\036kodosi-agents\npath\t{path}\n\036end\n'");
        program("sh", &facts);
    }

    async fn read(
        &self,
        provider: Provider,
        folder: &Path,
        index: u128,
    ) -> Result<ConversationPage> {
        let folder = folder.to_str().unwrap();
        read(&self.launcher(), provider, folder, &id(index), None).await
    }

    async fn resume(&self, provider: Provider, index: u128) -> Result<()> {
        validate_resume(&self.launcher(), provider, &self.folder, &id(index)).await
    }
}

#[tokio::test]
async fn a_conversation_opens_only_for_its_own_folder_and_never_through_a_link() {
    let home = Home::new();
    let (first, second) = (home.folder.join("a-b"), home.folder.join("a/b"));
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let name = |folder| claude::folder_of(folder).unwrap();
    assert_eq!(name(&first), name(&second));
    let path = home.claude(&first, 1, "");
    let before = fs::read(&path).unwrap();
    let launcher = home.launcher();
    let listed = async |folder: &Path| {
        discover_history(&launcher, Provider::Claude, folder.to_str(), None)
            .await
            .unwrap()
            .items
            .len()
    };
    assert_eq!((listed(&first).await, listed(&second).await), (1, 0));
    assert!(home.read(Provider::Claude, &first, 1).await.is_ok());
    assert!(home.read(Provider::Claude, &second, 1).await.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let project = path.parent().unwrap();
        let outside = home.root.path().join("outside");
        fs::rename(project, &outside).unwrap();
        symlink(&outside, project).unwrap();
        assert!(home.read(Provider::Claude, &first, 1).await.is_err());
        fs::remove_file(project).unwrap();
        fs::create_dir(project).unwrap();
        symlink(outside.join(path.file_name().unwrap()), &path).unwrap();
        assert!(home.read(Provider::Claude, &first, 1).await.is_err());
    }
}

#[tokio::test]
async fn reading_and_resuming_a_copilot_conversation_writes_nothing() {
    let home = Home::new();
    let path = home.copilot(2);
    let state = home.state(Provider::Copilot);
    let database = state.join("session-store.db");
    let before = (fs::read(&path).unwrap(), fs::read(&database).unwrap());
    let folder = home.folder.to_str();
    let list = discover_history(&home.launcher(), Provider::Copilot, folder, None)
        .await
        .unwrap();
    assert_eq!(list.items[0].title.as_deref(), Some("Example"));
    let page = home.read(Provider::Copilot, &home.folder, 2).await.unwrap();
    assert_eq!(page.entries[0].content, "hello");
    home.resume(Provider::Copilot, 2).await.unwrap();
    assert_eq!(
        (fs::read(&path).unwrap(), fs::read(&database).unwrap()),
        before
    );
}

#[tokio::test]
async fn a_conversation_that_may_still_be_open_is_not_resumed() {
    let home = Home::new();
    let path = home.copilot(1);
    let lock = |pid: u32| path.with_file_name(format!("inuse.{pid}.lock"));
    fs::write(lock(u32::MAX - 1), "").unwrap();
    assert!(
        home.resume(Provider::Copilot, 1).await.is_ok(),
        "a Copilot that was killed has ended too"
    );
    fs::write(lock(std::process::id()), "").unwrap();
    let still_open = async |provider: Provider| match home.resume(provider, 1).await {
        Err(Error::Refused(text)) => text == still_open(),
        _ => false,
    };
    assert!(still_open(Provider::Copilot).await);

    home.claude(&home.folder, 1, "");
    assert!(home.resume(Provider::Claude, 1).await.is_ok());
    let sessions = home.state(Provider::Claude).join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let active = json!({"sessionId": id(1), "cwd": home.folder, "pid": std::process::id()});
    fs::write(sessions.join("active.json"), active.to_string()).unwrap();
    assert!(still_open(Provider::Claude).await);
}

#[cfg(unix)]
#[tokio::test]
async fn codex_tells_its_conversations_itself_and_each_one_only_for_its_own_folder() {
    let home = Home::new();
    // What the real one (0.180) answers, with only what Kodosi reads of it.
    let list = json!({"nextCursor": "2026-12-26T02:44:06.769Z|2", "data": [
        {"id": id(1), "cwd": home.folder, "createdAt": 1_798_253_046, "updatedAt": 1_798_253_050,
         "name": "The yellow pears", "preview": "Count the yellow pears."},
        {"id": id(2), "cwd": home.folder, "createdAt": 1_798_253_046, "updatedAt": 1_798_253_046,
         "name": null, "preview": "look at the\n secret one"},
    ]});
    let thread = json!({"thread": {"id": id(2), "cwd": home.folder, "historyMode": "paginated"}});
    let items = json!({"nextCursor": "{\"rolloutOrdinal\":14}", "data": [
        {"item": {"type": "agentMessage", "text": "Done."}},
        {"item": {"type": "fileChange", "changes": [{"path": "/work/pear.txt", "diff": "yellow\n"}]}},
        {"item": {"type": "commandExecution",
                  "command": "/bin/zsh -lc 'API_TOKEN=verysecret echo Bearer hidden123'"}},
        {"item": {"type": "reasoning", "summary": []}},
        {"item": {"type": "userMessage", "content": [{"type": "text", "text": "look at the secret one"}]}},
    ]});
    home.codex([
        ("thread/list", list),
        ("thread/read", thread),
        ("thread/items/list", items),
    ]);

    let (launcher, folder) = (home.launcher(), home.folder.to_str());
    let list = discover_history(&launcher, Provider::Codex, folder, None).await;
    let list = list.unwrap();
    let title = |at: usize| list.items[at].title.as_deref();
    assert_eq!(title(0), Some("The yellow pears"));
    assert_eq!(title(1), Some("look at the secret one"));
    let updated = list.items[0].updated_at.as_deref();
    assert_eq!(updated, Some("2026-12-26T02:44:10Z"));
    let next = list.next_cursor.as_deref();
    assert_eq!(next, Some("2026-12-26T02:44:06.769Z|2"));

    let page = home.read(Provider::Codex, &home.folder, 2).await.unwrap();
    let said = page.entries.iter().map(|row| (&*row.role, &*row.content));
    assert_eq!(
        said.collect::<Vec<_>>(),
        [
            ("user", "look at the secret one"),
            ("tool_use", "API_TOKEN=<redacted> echo Bearer <redacted>"),
            ("tool_use", "/work/pear.txt"),
            ("assistant", "Done."),
        ]
    );
    assert_eq!(page.next_before.unwrap(), r#"{"rolloutOrdinal":14}"#);
    home.resume(Provider::Codex, 2).await.unwrap();

    let elsewhere = home.folder.parent().unwrap();
    assert!(home.read(Provider::Codex, elsewhere, 2).await.is_err());
    let resumed = validate_resume(&launcher, Provider::Codex, elsewhere, &id(2)).await;
    assert!(matches!(resumed, Err(Error::Invalid(_))));
}

#[cfg(unix)]
#[test]
fn a_process_group_names_the_conversation_that_comes_back_in_its_terminal() {
    let home = Home::new();
    let root = home.state(Provider::Claude);
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let own = std::process::id();
    let group = kodosi_pty::process_group(own).unwrap();
    for (name, conversation, pid) in [
        ("other.json", id(1), u32::MAX - 1),
        ("broken.json", "not an id".to_owned(), own),
        ("notes.txt", id(3), own),
    ] {
        let record = json!({"sessionId": conversation, "pid": pid});
        fs::write(sessions.join(name), record.to_string()).unwrap();
    }
    assert_eq!(claude_shown(&root, group), None);
    let record = json!({"sessionId": id(2), "pid": own, "kind": "bg"});
    fs::write(sessions.join("shown.json"), record.to_string()).unwrap();
    assert_eq!(claude_shown(&root, group), Some(id(2)));
    // A job in the background goes on there. A second one in the terminal would split the conversation.
    assert_eq!(claude_background(&root, None, &id(2)), Some(id(2)));
    assert_eq!(claude_background(&root, None, &id(1)), None);
}

#[test]
fn a_transcript_names_what_the_person_wrote_and_hides_commands_and_secrets() {
    let records = r#"{"type":"user","message":{"content":"<local-command-stdout>Private command output</local-command-stdout>"}}
{"type":"user","message":{"content":"<bash-input>pwd</bash-input>"}}
{"type":"user","isMeta":true,"message":{"content":"Provider bookkeeping."}}
{"type":"user","message":{"content":[{"type":"text","text":"Count the yellow pears."}]}}
{"type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":"human"},"prompt":"Also count green ones."}}
{"type":"attachment","attachment":{"type":"queued_command","commandMode":"prompt","origin":{"kind":"plugin"},"prompt":"Internal prompt"}}
{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash","input":{"command":"API_TOKEN=secret curl Bearer hidden"}}]}}
"#;
    let rows = decode::records(records, Preview::claude).unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row.content.as_str())
            .collect::<Vec<_>>(),
        [
            "Count the yellow pears.",
            "Also count green ones.",
            "API_TOKEN=<redacted> curl Bearer <redacted>"
        ]
    );
    let home = Home::new();
    let path = home.claude(&home.folder, 1, records);
    let read = claude::described(&mut fs::File::open(path).unwrap(), &id(1)).unwrap();
    assert_eq!(read.title.as_deref(), Some("Count the yellow pears."));
}

#[test]
fn paging_by_any_record_or_byte_boundary_reads_every_message_exactly_once() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let words = ["one", "δύο", "three 🚀", "四"];
    let records =
        words.map(|text| format!("{{\"type\":\"user\",\"message\":{{\"content\":\"{text}\"}}}}\n"));
    let source = records.concat();
    let largest = records.iter().map(String::len).max().unwrap();
    for transcript in [source.as_str(), source.trim_end()] {
        fs::write(file.path(), transcript).unwrap();
        for limit in 1..=words.len() {
            for bytes in largest..=transcript.len() {
                let mut before: Option<String> = None;
                let mut seen = Vec::new();
                for _ in 0..=transcript.len() {
                    let file = file.reopen().unwrap();
                    let most = (limit, bytes as u64);
                    let page = read::page(file, Preview::claude, before.as_deref(), most).unwrap();
                    seen.extend(page.entries.into_iter().rev().map(|entry| entry.content));
                    before = page.next_before;
                    if before.is_none() {
                        break;
                    }
                }
                let expected = words.into_iter().rev().collect::<Vec<_>>();
                assert_eq!(seen, expected, "limit {limit}, bytes {bytes}");
            }
        }
    }
}
