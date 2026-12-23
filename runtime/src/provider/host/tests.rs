use std::{
    fs,
    path::{Path, PathBuf},
};

use rusqlite::Connection;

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
            Provider::Copilot => ".copilot",
        })
    }

    fn claude(&self, directory: &Path, index: u128, records: &str) -> PathBuf {
        let project = self
            .state(Provider::Claude)
            .join("projects")
            .join(storage::encoded_claude_directory(directory).unwrap());
        fs::create_dir_all(&project).unwrap();
        let path = project.join(format!("{}.jsonl", id(index)));
        let first = serde_json::json!({"type": "system", "cwd": directory});
        fs::write(&path, format!("{first}\n{records}")).unwrap();
        path
    }

    fn copilot(&self, index: u128) -> (PathBuf, String) {
        let root = self.state(Provider::Copilot);
        let session = root.join("session-state").join(id(index));
        fs::create_dir_all(&session).unwrap();
        let path = session.join("events.jsonl");
        let start =
            serde_json::json!({"type": "session.start", "data": {"context": {"cwd": self.folder}}});
        let said = r#"{"type":"user.message","data":{"content":"hello"}}"#;
        let ended = format!("{start}\n{said}\n{{\"type\":\"session.shutdown\"}}\n");
        fs::write(&path, &ended).unwrap();
        let index_file = Connection::open(root.join("session-store.db")).unwrap();
        index_file.execute_batch("CREATE TABLE IF NOT EXISTS sessions(id TEXT PRIMARY KEY, cwd TEXT, summary TEXT, created_at TEXT, updated_at TEXT);").unwrap();
        index_file
            .execute(
                "INSERT INTO sessions VALUES (?1, ?2, 'Example', '2026-09-11', '2026-09-11')",
                [&id(index), self.folder.to_str().unwrap()],
            )
            .unwrap();
        (path, ended)
    }

    async fn read(
        &self,
        provider: Provider,
        folder: &Path,
        index: u128,
    ) -> Result<ConversationPage, String> {
        read(
            &self.state(provider),
            provider,
            folder.to_str().unwrap(),
            &id(index),
            None,
            None,
            None,
        )
        .await
    }

    async fn resume(&self, provider: Provider, index: u128) -> Result<PathBuf, String> {
        let folder = self.folder.to_str().unwrap();
        validate_resume(&self.state(provider), provider, folder, &id(index)).await
    }
}

#[tokio::test]
async fn a_conversation_opens_only_for_its_own_folder_and_never_through_a_link() {
    let home = Home::new();
    let (first, second) = (home.folder.join("a-b"), home.folder.join("a/b"));
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    assert_eq!(
        storage::encoded_claude_directory(&first),
        storage::encoded_claude_directory(&second)
    );
    let path = home.claude(&first, 1, "");
    let state = home.state(Provider::Claude);
    let listed = async |folder: &Path| {
        discover_history(&state, Provider::Claude, folder.to_str(), None, None, None)
            .await
            .unwrap()
            .items
            .len()
    };
    assert_eq!((listed(&first).await, listed(&second).await), (1, 0));
    assert!(home.read(Provider::Claude, &first, 1).await.is_ok());
    assert!(home.read(Provider::Claude, &second, 1).await.is_err());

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
    let (path, _) = home.copilot(2);
    let state = home.state(Provider::Copilot);
    let database = state.join("session-store.db");
    let before = (fs::read(&path).unwrap(), fs::read(&database).unwrap());
    let folder = home.folder.to_str();
    let list = discover_history(&state, Provider::Copilot, folder, None, None, None)
        .await
        .unwrap();
    assert_eq!(list.items[0].title.as_deref(), Some("Example"));
    let page = home.read(Provider::Copilot, &home.folder, 2).await.unwrap();
    assert_eq!(page.entries[0].content, "hello");
    assert_eq!(
        home.resume(Provider::Copilot, 2).await.unwrap(),
        home.folder
    );
    assert_eq!(
        (fs::read(&path).unwrap(), fs::read(&database).unwrap()),
        before
    );
}

#[tokio::test]
async fn a_conversation_that_may_still_be_open_is_not_resumed() {
    let home = Home::new();
    let (path, ended) = home.copilot(1);
    for tail in [
        "{\"type\":\"session.start\",\"data\":",
        "{\"type\":\"user.message\",\"data\":{\"content\":\"new work\"}}\n",
    ] {
        fs::write(&path, format!("{ended}{tail}")).unwrap();
        let refused = home.resume(Provider::Copilot, 1).await.unwrap_err();
        assert!(refused.contains("may still be open"), "{refused}");
    }

    home.claude(&home.folder, 1, "");
    assert!(home.resume(Provider::Claude, 1).await.is_ok());
    let sessions = home.state(Provider::Claude).join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let active =
        serde_json::json!({"sessionId": id(1), "cwd": home.folder, "pid": std::process::id()});
    fs::write(sessions.join("active.json"), active.to_string()).unwrap();
    let refused = home.resume(Provider::Claude, 1).await.unwrap_err();
    assert!(refused.contains("may already be open"), "{refused}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_process_group_names_the_conversation_that_comes_back_in_its_terminal() {
    let home = Home::new();
    let root = home.state(Provider::Claude);
    let sessions = root.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let own = std::process::id();
    let group = kodosi_pty::process_group(own).unwrap();
    let shown = || shown_conversation(Agent::Claude, root.clone(), group, None);
    for (name, conversation, pid) in [
        ("other.json", id(1), u32::MAX - 1),
        ("broken.json", "not an id".to_owned(), own),
        ("notes.txt", id(3), own),
    ] {
        let record = serde_json::json!({"sessionId": conversation, "pid": pid});
        fs::write(sessions.join(name), record.to_string()).unwrap();
    }
    assert_eq!(shown().await, None);
    let record = serde_json::json!({"sessionId": id(2), "pid": own, "kind": "bg"});
    fs::write(sessions.join("shown.json"), record.to_string()).unwrap();
    assert_eq!(shown().await, Some(id(2)));
    // A job in the background goes on there. A second one in the terminal would split the conversation.
    assert_eq!(
        claude_background(root.clone(), None, id(2)).await,
        Some(id(2))
    );
    assert_eq!(claude_background(root.clone(), None, id(1)).await, None);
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
    let rows = decode::conversation(Provider::Claude, records).unwrap();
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
    let read = storage::claude_conversation(&mut fs::File::open(path).unwrap(), &id(1)).unwrap();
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
                let mut cursor = None;
                let mut seen = Vec::new();
                loop {
                    let file = file.reopen().unwrap();
                    let page = read::page(file, Provider::Claude, cursor, Some(limit), Some(bytes))
                        .unwrap();
                    seen.extend(page.entries.into_iter().rev().map(|entry| entry.content));
                    let Some(next) = page.next_before_byte else {
                        break;
                    };
                    assert!(next < cursor.unwrap_or(transcript.len() as u64));
                    cursor = Some(next);
                }
                let expected = words.into_iter().rev().collect::<Vec<_>>();
                assert_eq!(seen, expected, "limit {limit}, bytes {bytes}");
            }
        }
    }
}
