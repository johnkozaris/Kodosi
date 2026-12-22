use crate::dosi::{
    DosiBody, DosiEntry, DosiItem, DosiLog, DosiRecord, Output,
    chat::{Account, Chat},
    conversation::MAX_TEXT_BYTES,
    store::{Book, Store},
};

fn reply(sequence: u64) -> DosiItem {
    DosiItem {
        id: sequence.to_string(),
        turn: "turn".into(),
        at: 1,
        computer: None,
        body: DosiBody::Text {
            text: "🌊".repeat(MAX_TEXT_BYTES / 4),
            live: false,
            emotion: None,
        },
    }
}

fn entry(sequence: u64) -> DosiEntry {
    DosiEntry {
        sequence,
        mine: true,
        device: String::new(),
        record: DosiRecord::Item {
            conversation: "chat".into(),
            item: reply(sequence),
        },
    }
}

#[test]
fn a_large_history_keeps_the_newest_complete_replies_after_reopening() {
    let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    let store = Store::open(dir.path());
    store.append(Book::Local, &[entry(1)]);
    assert_eq!(store.log(Book::Local).sequence, 1);
    let entries = (2..=34).map(entry).collect::<Vec<_>>();
    store.append(Book::Local, &entries);
    let log = Store::open(dir.path()).log(Book::Local);
    assert_eq!(log.sequence, 34);
    assert!(log.entries.len() >= 2);
    assert!(entries.ends_with(&log.entries));
    store.append(Book::Local, &[entry(35)]);
    let next = Store::open(dir.path()).log(Book::Local);
    assert_eq!(next.sequence, 35);
    assert!(next.entries.starts_with(&log.entries));
    let (chat, _messages) = Chat::load(dir.path());
    assert_eq!(chat.conversation_snapshot().1, [reply(35)]);
    assert_eq!(chat.page("35").items, [reply(34)]);
}

#[tokio::test]
async fn replacing_a_shared_log_keeps_the_last_readable_copy_through_failure_and_restart() {
    let parent = kodosi_os::fs::canonicalize(&std::env::temp_dir()).unwrap();
    let dir = tempfile::tempdir_in(parent).unwrap();
    let account = Account {
        user: uuid::Uuid::now_v7(),
        device: "phone".into(),
        computer: String::new(),
    };
    let book = Book::Shared(account.user);
    let store = Store::open(dir.path());
    store.append(book, &[entry(8)]);
    let (mut chat, _messages) = Chat::load(dir.path());
    let mut out = Output::default();
    chat.switch_account(Some(account.clone()), &mut out);
    assert_eq!(out.sync, Some(8));
    let previous = chat.generation();
    let reset = DosiLog {
        reset: true,
        ..DosiLog::default()
    };
    chat.synced(previous, Ok(reset), &mut out).unwrap();
    assert_eq!(out.sync, Some(0));
    assert!(!chat.ready());
    assert_eq!(chat.conversation_snapshot().1, [reply(8)]);
    chat.synced(
        chat.generation(),
        Err(crate::network::Error::ProjectKeysPending),
        &mut out,
    );
    let waiting = chat.sync_problem().unwrap();
    let reason = crate::text::Text::plain("Unverified project identity");
    chat.synced(
        chat.generation(),
        Err(crate::network::Error::Trust(reason.clone())),
        &mut out,
    );
    let blocked = chat.sync_problem().unwrap();
    assert_ne!(blocked, reason);
    assert_ne!(blocked, waiting);
    assert_eq!(store.log(book).entries, [entry(8)]);
    let (mut chat, _messages) = Chat::load(dir.path());
    let mut opening = Output::default();
    chat.switch_account(Some(account.clone()), &mut opening);
    assert_eq!(opening.sync, Some(0));
    assert!(!chat.ready());
    assert_eq!(chat.conversation_snapshot().1, [reply(8)]);
    chat.synced(chat.generation(), Ok(DosiLog::default()), &mut opening)
        .unwrap();
    assert!(chat.ready());
    assert!(chat.conversation().is_none());
    assert!(store.log(book).entries.is_empty());
    let saved = dir
        .path()
        .join(format!("dosi/shared/{}.previous.jsonl", account.user));
    let bytes = std::fs::read(saved).unwrap();
    assert_eq!(
        serde_json::from_slice::<DosiEntry>(&bytes).unwrap(),
        entry(8)
    );
    store.append(book, &[entry(1)]);
    assert_eq!(store.log(book).entries, [entry(1)]);
}
