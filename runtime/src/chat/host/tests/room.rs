use super::*;

async fn greet<S>(mut stream: S, session: uuid::Uuid, count: usize) -> String
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let mut events = vec![json!({
        "k": "hello",
        "t": 1,
        "agent": "claude",
        "session": "11111111-1111-4111-8111-111111111111",
    })];
    events.resize(count, json!({"k":"stepEnd"}));
    let body = json!({
        "v": super::super::claude::VERSION,
        "terminal": session.to_string(),
        "link": "greeting",
        "batch": 1,
        "events": events,
    })
    .to_string();
    let request = format!(
        "POST /v1/events HTTP/1.1\r\nhost: kodosi\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("the host reads");
    let mut answer = vec![0; 256];
    let read = tokio::time::timeout(std::time::Duration::from_secs(5), stream.read(&mut answer))
        .await
        .expect("the host answers in time")
        .expect("the host answers");
    String::from_utf8_lossy(&answer[..read])
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned()
}

#[tokio::test]
async fn a_batch_over_the_event_limit_is_rejected_before_the_greeting_takes_effect() {
    let root = tempfile::tempdir().unwrap();
    let links = Links::serve(root.path()).await;
    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let file = std::path::Path::new(address(&chat, LINK_VARIABLE).unwrap());
    let stream = kodosi_os::ipc::connect_file(file).await.unwrap();
    assert_eq!(
        greet(stream, session, link::MOST_EVENTS + 1).await,
        "HTTP/1.1 413 Content Too Large"
    );
    assert!(chat.handle.linked().borrow().is_none());
    let stream = kodosi_os::ipc::connect_file(file).await.unwrap();
    assert_eq!(
        greet(stream, session, link::MOST_EVENTS).await,
        "HTTP/1.1 204 No Content"
    );
    linked(&chat).await;
    links.shutdown().await;
}

#[tokio::test]
async fn an_agent_reaches_the_chat_of_its_session_at_the_addresses_that_the_session_names() {
    let root = tempfile::tempdir().expect("a data root");
    let links = Links::serve(root.path()).await;

    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let file = address(&chat, LINK_VARIABLE).expect("the session names its socket file");
    let stream = kodosi_os::ipc::connect_file(std::path::Path::new(file))
        .await
        .expect("the host serves the socket file");
    assert_eq!(greet(stream, session, 1).await, "HTTP/1.1 204 No Content");
    linked(&chat).await;

    let session = uuid::Uuid::now_v7();
    let chat = links.room(session, root.path().join("files"));
    let pipe = address(&chat, PIPE_VARIABLE);
    assert_eq!(pipe.is_some(), cfg!(windows));
    #[cfg(windows)]
    {
        let stream = tokio::net::windows::named_pipe::ClientOptions::new()
            .open(pipe.expect("the session names its pipe"))
            .expect("the host serves the pipe");
        assert_eq!(greet(stream, session, 1).await, "HTTP/1.1 204 No Content");
        linked(&chat).await;
    }
}

#[tokio::test]
async fn a_saved_prompt_only_reaches_the_chosen_agent_as_text() {
    use crate::agents::Agent;
    let chat = ChatHandle::spawn("recipient".into(), None, None, None);
    assert!(
        report(
            &chat,
            "chosen",
            1,
            vec![json!({"k":"hello","agent":"copilot"})]
        )
        .await
    );
    let mut viewer = chat.attach("me".into(), "Me".into()).await.unwrap();
    let destination = initial(&mut viewer).await.destination;
    let text = "  /plan @another\n  keep this line\t ";
    for (id, agent, refused) in [
        ("stale", Agent::Claude, true),
        ("chosen", Agent::Copilot, false),
    ] {
        send(
            &viewer,
            &ChatRequest::Send {
                destination: destination.clone(),
                id: id.into(),
                text: text.into(),
                prompt_for: Some(agent),
                literal: false,
                pictures: Vec::new(),
                files: Vec::new(),
            },
        )
        .await;
        loop {
            if let ChatFrame::Sent {
                id: sent, refusal, ..
            } = frame(&mut viewer).await
            {
                assert_eq!(sent, id);
                assert_eq!(refusal.is_some(), refused);
                break;
            }
        }
    }
    assert_eq!(
        commands_for(&chat, "chosen").await,
        [json!({"do":"prompt","n":1,"text":text})]
    );
}

#[tokio::test]
async fn delayed_controls_do_not_reach_a_new_conversation_or_interrupt_its_next_turn() {
    let terminal = "other".to_owned();
    let peer = Peer {
        shown: ChatPeer {
            terminal: terminal.clone(),
            name: "Review".into(),
            agent: "codex".into(),
            place: String::new(),
        },
        name: "Review".into(),
        agent: crate::agents::Agent::Codex,
    };
    let (_peers, watch) = tokio::sync::watch::channel(std::sync::Arc::new(vec![peer]));
    let chat = ChatHandle::spawn("controls".into(), Some(watch), None, None);
    let hello = |session| {
        vec![
            json!({"k":"hello","agent":"claude","session":session,"settings":true}),
            json!({"k":"settings","rows":[{"key":"mode","kind":"choice","value":"ask","options":["ask","auto"]}]}),
            json!({"k":"turn"}),
        ]
    };
    assert!(report(&chat, "one", 1, hello("first")).await);
    let mut viewer = chat.attach("a".into(), "A".into()).await.unwrap();
    let old = initial(&mut viewer).await;
    assert!(report(&chat, "two", 1, hello("second")).await);
    let next = snapshot(&chat).await;
    assert_ne!(next.destination, old.destination);
    let settings = ChatRequest::Settings {
        destination: next.destination.clone(),
    };
    for action in [
        ChatRequest::Stop {
            destination: old.destination.clone(),
            revision: old.revision,
        },
        ChatRequest::HandOff {
            destination: old.destination.clone(),
            terminal: terminal.clone(),
        },
        ChatRequest::Set {
            destination: old.destination.clone(),
            key: "mode".into(),
            value: "auto".into(),
        },
        settings.clone(),
    ] {
        send(&viewer, &action).await;
    }
    assert_eq!(commands_for(&chat, "two").await, [json!({"do":"settings"})]);
    let state = snapshot(&chat).await;
    assert!(state.queued.is_empty());
    assert_eq!(state.settings[0].value, "ask");
    assert!(
        report(
            &chat,
            "two",
            2,
            vec![
                json!({"k":"turnEnd","reason":"answer"}),
                json!({"k":"turn"})
            ]
        )
        .await
    );
    let fresh = snapshot(&chat).await;
    assert_eq!(fresh.destination, next.destination);
    let stop = |revision| ChatRequest::Stop {
        destination: next.destination.clone(),
        revision,
    };
    send(&viewer, &stop(next.revision)).await;
    send(&viewer, &settings).await;
    assert_eq!(commands_for(&chat, "two").await, [json!({"do":"settings"})]);
    assert!(
        report(
            &chat,
            "two",
            3,
            vec![json!({"k":"text","block":0,"text":"Writing"})]
        )
        .await
    );
    send(&viewer, &stop(fresh.revision)).await;
    assert_eq!(commands_for(&chat, "two").await, [json!({"do":"stop"})]);
    send(
        &viewer,
        &ChatRequest::Set {
            destination: fresh.destination.clone(),
            key: "mode".into(),
            value: "auto".into(),
        },
    )
    .await;
    assert_eq!(
        commands_for(&chat, "two").await,
        [json!({"do":"set","key":"mode","value":"auto"})]
    );

    send(&viewer, &stop(fresh.revision)).await;
    accepted(&mut viewer, &message(&fresh.destination, "barrier", "")).await;
    assert!(
        report(
            &chat,
            "two",
            4,
            vec![
                json!({"k":"turnEnd","reason":"answer"}),
                json!({"k":"turn"})
            ]
        )
        .await
    );
    send(&viewer, &settings).await;
    assert_eq!(commands_for(&chat, "two").await, [json!({"do":"settings"})]);

    send(
        &viewer,
        &ChatRequest::HandOff {
            destination: fresh.destination.clone(),
            terminal,
        },
    )
    .await;
    accepted(&mut viewer, &message(&fresh.destination, "final", "")).await;
    assert!(
        snapshot(&chat)
            .await
            .queued
            .iter()
            .any(|queued| queued.handoff.is_some())
    );
}

#[tokio::test]
async fn meeting_notes_reach_only_the_chosen_agent_as_one_literal_prompt() {
    let chat = ChatHandle::spawn("meeting".into(), None, None, None);
    assert!(report(&chat, "one", 1, vec![json!({"k":"hello","agent":"claude"})]).await);
    let text = "Write meeting notes from “/tmp/@other/Call 09.30.md”.";
    assert!(
        chat.prompt(crate::agents::Agent::Codex, text.into())
            .await
            .is_err()
    );
    chat.prompt(crate::agents::Agent::Claude, text.into())
        .await
        .unwrap();
    assert_eq!(
        commands_for(&chat, "one").await,
        [json!({"do":"prompt","n":1,"text":text,"literal":true})]
    );
}

#[tokio::test]
async fn a_replacement_provider_cannot_receive_the_previous_providers_prompt() {
    let chat = ChatHandle::spawn("replace".into(), None, None, None);
    let hello = || vec![json!({"k":"hello","agent":"copilot"})];
    assert!(report(&chat, "one", 1, hello()).await);
    let mut viewer = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let destination = initial(&mut viewer).await.destination;
    accepted(
        &mut viewer,
        &ChatRequest::Send {
            destination: destination.clone(),
            id: "old".into(),
            text: "only for Copilot".into(),
            prompt_for: Some(crate::agents::Agent::Copilot),
            literal: false,
            pictures: Vec::new(),
            files: Vec::new(),
        },
    )
    .await;
    assert!(snapshot(&chat).await.queued[0].given.is_none());

    assert!(report(&chat, "two", 1, vec![json!({"k":"hello","agent":"claude"})]).await);
    assert!(!report(&chat, "one", 1, hello()).await, "late greeting");
    let destination = snapshot(&chat).await.destination;
    accepted(&mut viewer, &message(&destination, "new", "for Claude")).await;
    assert_eq!(
        commands_for(&chat, "two").await,
        [json!({"do":"prompt","n":1,"text":"for Claude"})]
    );
    let shown = snapshot(&chat).await;
    let old = &shown.queued[0];
    assert_eq!(old.text, "only for Copilot");
    assert!(old.refused.is_some());
    assert!(old.given.is_none());
    assert!(shown.queued[1].starting);
    send(&viewer, &ChatRequest::Unqueue { id: old.id.clone() }).await;
    accepted(&mut viewer, &message(&destination, "last", "one more")).await;
    assert_eq!(
        commands_for(&chat, "two").await,
        [json!({"do":"prompt","n":2,"text":"one more"})]
    );
    assert_eq!(snapshot(&chat).await.queued.len(), 2);
}

#[tokio::test]
async fn a_replacement_connection_to_the_same_agent_takes_only_the_unremoved_message() {
    let chat = ChatHandle::spawn("reconnect".into(), None, None, None);
    let hello = || vec![json!({"k":"hello","agent":"claude","session":"convo"})];
    assert!(report(&chat, "first", 1, hello()).await);
    let mut viewer = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let destination = initial(&mut viewer).await.destination;
    accepted(&mut viewer, &message(&destination, "one", "remove")).await;
    let first = snapshot(&chat).await.queued[0].id.clone();
    send(&viewer, &ChatRequest::Unqueue { id: first }).await;
    accepted(&mut viewer, &message(&destination, "two", "keep")).await;
    assert!(report(&chat, "second", 1, hello()).await);
    assert_eq!(
        commands_for(&chat, "second").await,
        [json!({"do":"prompt","n":1,"text":"keep"})]
    );
}

#[tokio::test]
async fn a_rejected_answer_reopens_only_for_its_sender() {
    let chat = ChatHandle::spawn("answer".into(), None, None, None);
    let (before, _) = split_at(record!("always"), "\"answer\"");
    let mut batch = vec![json!({"k":"hello","agent":"claude"})];
    batch.extend(events(&before));
    let native = batch.last().unwrap()["ask"].as_str().unwrap().to_owned();
    assert!(report(&chat, "one", 1, batch).await);
    let mut sender = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let mut other = chat.attach("pat".into(), "Pat".into()).await.unwrap();
    let ask = initial(&mut sender).await.asks[0].id.clone();
    assert_eq!(initial(&mut other).await.asks[0].id, ask);
    let mut waiting = wait_for_ask(&chat, "one", &native).await;
    let answer = |answer| ChatRequest::Answer {
        ask: ask.clone(),
        answer,
    };
    send(&sender, &answer(ChatAnswer::Answers { answers: vec![] })).await;
    assert_eq!(
        frame(&mut sender).await,
        ChatFrame::AnswerRejected(ask.clone())
    );
    assert!(matches!(
        waiting.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));
    send(&other, &answer(ChatAnswer::Allow)).await;
    assert!(matches!(frame(&mut other).await, ChatFrame::Update(_)));
    assert!(matches!(
        waiting.try_recv(),
        Ok(super::super::room::Asked::Decision(_))
    ));
    assert!(snapshot(&chat).await.asks.is_empty());
}

#[tokio::test]
async fn a_replacement_link_alone_can_collect_its_answer() {
    use super::super::room::Asked;
    let chat = ChatHandle::spawn("question".into(), None, None, None);
    let mut batch = vec![json!({"k":"hello","agent":"copilot"})];
    let (before, _) = split_at(copilot!("always"), "\"answer\"");
    batch.extend(events(&before));
    let native = batch.last().unwrap()["ask"].as_str().unwrap().to_owned();
    assert!(report(&chat, "stale", 1, batch.clone()).await);
    let old = snapshot(&chat).await.asks[0].id.clone();
    assert!(report(&chat, "current", 1, batch).await);
    let ask = snapshot(&chat).await.asks[0].id.clone();
    assert_ne!(old, ask, "the provider reused the same number");
    let mut viewer = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let destination = initial(&mut viewer).await.destination;
    send(
        &viewer,
        &ChatRequest::Answer {
            ask: old,
            answer: ChatAnswer::Allow,
        },
    )
    .await;
    accepted(&mut viewer, &message(&destination, "barrier", "wait")).await;
    assert_eq!(snapshot(&chat).await.asks[0].id, ask);
    send(
        &viewer,
        &ChatRequest::Answer {
            ask,
            answer: ChatAnswer::Allow,
        },
    )
    .await;
    accepted(&mut viewer, &message(&destination, "after", "later")).await;
    assert!(snapshot(&chat).await.asks.is_empty());
    for (link, expects) in [("stale", false), ("current", true)] {
        let asked = wait_for_ask(&chat, link, &native).await;
        assert_eq!(matches!(asked.await.unwrap(), Asked::Decision(_)), expects);
    }
}

#[tokio::test]
async fn a_full_chat_tells_the_viewer_and_keeps_no_picture_of_the_message() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().expect("a folder");
    let kept = kodosi_os::fs::canonicalize(folder.path())
        .expect("the folder")
        .join("a");
    let chat = ChatHandle::spawn("a".to_owned(), None, Some(kept.clone()), None);
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    let destination = initial(&mut viewer).await.destination;
    for number in 1..MOST_QUEUED {
        let text = format!("Message {number}");
        send(
            &viewer,
            &ChatRequest::Send {
                destination: destination.clone(),
                id: number.to_string(),
                text,
                prompt_for: None,
                literal: false,
                pictures: Vec::new(),
                files: Vec::new(),
            },
        )
        .await;
    }
    send(
        &viewer,
        &ChatRequest::Send {
            destination: destination.clone(),
            id: "command".to_owned(),
            text: "/compact".to_owned(),
            prompt_for: None,
            literal: false,
            pictures: Vec::new(),
            files: Vec::new(),
        },
    )
    .await;
    send(
        &viewer,
        &ChatRequest::Send {
            destination: destination.clone(),
            id: "late".to_owned(),
            text: "What is on it?".to_owned(),
            prompt_for: None,
            literal: false,
            pictures: vec![base64::engine::general_purpose::STANDARD.encode(PICTURE)],
            files: Vec::new(),
        },
    )
    .await;

    let refusal = loop {
        if let ChatFrame::Sent { id, refusal, .. } = frame(&mut viewer).await
            && id == "late"
        {
            break refusal;
        }
    };
    assert_eq!(
        refusal.map(|refusal| refusal.to_string()).as_deref(),
        Some("There are 16 messages waiting. Remove one or wait for the agent to read one.")
    );
    assert!(!kept.exists());
}

async fn answered_and_waiting(
    viewer: &mut crate::canvas::PipeEnds,
    answers: usize,
    waiting: usize,
) -> (Vec<(String, Option<crate::text::Text>)>, Vec<String>) {
    let (mut heard, mut queued) = (Vec::new(), Vec::new());
    while heard.len() < answers || queued.len() < waiting {
        match frame(viewer).await {
            ChatFrame::Sent { id, refusal, .. } => heard.push((id, refusal)),
            ChatFrame::Update(update) => {
                for change in update.changes {
                    if let ChatChange::Queued { queued: now } = change {
                        queued = now.into_iter().map(|queued| queued.text).collect();
                    }
                }
            }
            ChatFrame::Snapshot(snapshot) => {
                queued = snapshot
                    .queued
                    .into_iter()
                    .map(|queued| queued.text)
                    .collect();
            }
            ChatFrame::Picture(_) | ChatFrame::AnswerRejected(_) | ChatFrame::Draft { .. } => {}
        }
    }
    (heard, queued)
}

async fn chat_with_a_queue() -> (ChatHandle, crate::canvas::PipeEnds, String) {
    chat_that_keeps_files(None).await
}

async fn chat_that_keeps_files(
    files: Option<std::path::PathBuf>,
) -> (ChatHandle, crate::canvas::PipeEnds, String) {
    let chat = ChatHandle::spawn("a".to_owned(), None, files, None);
    assert!(report(&chat, "one", 1, events(record!("text"))).await);
    let mut viewer = chat
        .attach("sam".to_owned(), "Sam".to_owned())
        .await
        .expect("the chat opens");
    let destination = initial(&mut viewer).await.destination;
    (chat, viewer, destination)
}

#[tokio::test]
async fn a_late_attachment_cannot_cross_a_chat_reset_on_the_same_pipe() {
    use base64::Engine as _;
    let folder = tempfile::tempdir().unwrap();
    let files = kodosi_os::fs::canonicalize(folder.path())
        .unwrap()
        .join("kept");
    let (chat, mut viewer, original) = chat_that_keeps_files(Some(files)).await;
    let delivered = message(&original, "accepted", "Earlier");
    accepted(&mut viewer, &delivered).await;
    let mut upload = message(&original, "upload", "Review my file");
    let ChatRequest::Send { files, .. } = &mut upload else {
        unreachable!()
    };
    files.push(ChatSentFile {
        name: "private.txt".into(),
        data: base64::engine::general_purpose::STANDARD.encode("original chat"),
    });
    assert!(
        report(
            &chat,
            "next",
            1,
            vec![json!({"k":"hello", "agent":"copilot"})]
        )
        .await
    );
    let current = loop {
        if let ChatFrame::Update(update) = frame(&mut viewer).await
            && let Some(ChatChange::Reset { destination }) = update.changes.first()
        {
            break destination.clone();
        }
    };
    assert_ne!(current, original);
    assert_eq!(current, snapshot(&chat).await.destination);
    send(&viewer, &upload).await;
    let (replies, _) = answered_and_waiting(&mut viewer, 1, 0).await;
    assert_eq!(
        replies[0].1.as_ref().unwrap().to_string(),
        "This message was not sent to the new conversation."
    );
    let unsent = snapshot(&chat).await.queued;
    assert_eq!(unsent[1].text, "Review my file");
    assert_eq!(unsent[1].files[0].name, "private.txt");
    assert!(
        unsent[1].refused.is_some() && unsent[1].given.is_none(),
        "the person still sees what did not go out, and the agent does not get it"
    );
    accepted(&mut viewer, &delivered).await;
    send(&viewer, &message(&current, "accepted", "Earlier")).await;
    let (replies, _) = answered_and_waiting(&mut viewer, 1, 0).await;
    assert!(
        replies[0].1.is_some(),
        "an old receipt cannot acknowledge a new conversation"
    );
    accepted(&mut viewer, &message(&current, "current", "Now")).await;
    let shown = snapshot(&chat).await;
    assert_eq!(shown.queued.len(), 3);
    assert!(
        shown.queued[..2]
            .iter()
            .all(|queued| queued.refused.is_some())
    );
    assert_eq!(shown.queued[2].text, "Now");
}

#[tokio::test]
async fn a_viewer_that_falls_behind_reopens_at_the_current_revision() {
    let (chat, slow, _) = chat_with_a_queue().await;
    let last = 2 + slow.receiver.max_capacity() as u64;
    for batch in 2..=last {
        assert!(
            report(
                &chat,
                "one",
                batch,
                vec![json!({"k":"cwd", "cwd":format!("/work/{batch}")})]
            )
            .await
        );
    }
    tokio::time::timeout(std::time::Duration::from_secs(2), slow.sender.closed())
        .await
        .expect("missing an update retires the whole pipe");
    let mut again = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let ChatFrame::Snapshot(snapshot) = frame(&mut again).await else {
        panic!("a new pipe starts with a snapshot");
    };
    assert_eq!(snapshot.facts.folder, Some(format!("/work/{last}")));
}

#[tokio::test]
async fn a_viewer_that_cannot_receive_an_acknowledgement_does_not_send_a_message() {
    let (chat, mut old, destination) = chat_with_a_queue().await;
    old.receiver.close();
    send(&old, &message(&destination, "unread", "Please wait")).await;
    tokio::time::timeout(std::time::Duration::from_secs(2), old.sender.closed())
        .await
        .expect("the old request pipe is retired too");
    let mut again = chat.attach("sam".into(), "Sam".into()).await.unwrap();
    let ChatFrame::Snapshot(snapshot) = frame(&mut again).await else {
        panic!("a new pipe starts with the current conversation");
    };
    assert!(
        snapshot
            .queued
            .iter()
            .all(|queued| queued.text != "Please wait")
    );
}

#[tokio::test]
async fn slash_inputs_preserve_real_files_or_refuse_before_keeping_them() {
    for (text, literal, accepts) in [
        ("/compact", false, false),
        ("/plan read it", false, true),
        ("/tmp/example.txt", false, true),
        ("/review", true, true),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let kept = kodosi_os::fs::canonicalize(folder.path())
            .unwrap()
            .join("files");
        let chat = ChatHandle::spawn("recipient".into(), None, Some(kept.clone()), None);
        assert!(
            report(
                &chat,
                "link",
                1,
                vec![json!({"k":"hello","agent":"copilot"})]
            )
            .await
        );
        let mut viewer = chat.attach("me".into(), "Me".into()).await.unwrap();
        let destination = initial(&mut viewer).await.destination;
        let request = ChatRequest::Send {
            destination,
            id: "file".into(),
            text: text.into(),
            prompt_for: None,
            literal,
            pictures: Vec::new(),
            files: vec![ChatSentFile {
                name: "notes.txt".into(),
                data: "YWJj".into(),
            }],
        };
        send(&viewer, &request).await;
        let (answers, _) = answered_and_waiting(&mut viewer, 1, 0).await;
        assert_eq!(answers[0].1.is_none(), accepts, "{text}");
        if accepts {
            let sent = commands_for(&chat, "link").await;
            assert_eq!(sent[0]["do"], "prompt");
            let path = sent[0]["text"]
                .as_str()
                .unwrap()
                .split_once("The person sent a file: ")
                .unwrap()
                .1;
            assert_eq!(std::fs::read(path).unwrap(), b"abc");
            assert_eq!(snapshot(&chat).await.queued[0].files.len(), 1);
        } else {
            assert!(snapshot(&chat).await.queued.is_empty());
            assert!(!kept.exists());
        }
    }
}

#[tokio::test]
async fn a_message_cannot_silently_lose_an_attachment_without_file_storage() {
    let (_chat, mut viewer, destination) = chat_with_a_queue().await;
    let mut request = message(&destination, "m", "Please see the file");
    let ChatRequest::Send { files, .. } = &mut request else {
        unreachable!()
    };
    files.push(ChatSentFile {
        name: "sample.txt".into(),
        data: "YWJj".into(),
    });
    send(&viewer, &request).await;
    let (answers, _) = answered_and_waiting(&mut viewer, 1, 0).await;
    assert!(answers[0].1.is_some());
    send(&viewer, &message(&destination, "m", "Corrected")).await;
    let (answers, queued) = answered_and_waiting(&mut viewer, 1, 1).await;
    assert!(answers[0].1.is_none());
    assert_eq!(queued, ["Corrected"]);
}

#[tokio::test]
async fn a_message_without_room_for_its_full_text_is_refused_and_can_be_corrected() {
    let (_chat, mut viewer, destination) = chat_with_a_queue().await;
    send(
        &viewer,
        &message(&destination, "m", &"x".repeat(MOST_MESSAGE + 1)),
    )
    .await;
    let (answers, _) = answered_and_waiting(&mut viewer, 1, 0).await;
    assert!(answers[0].1.is_some());

    send(&viewer, &message(&destination, "m", "A shorter message")).await;
    let (answers, queued) = answered_and_waiting(&mut viewer, 1, 1).await;
    assert!(answers[0].1.is_none());
    assert_eq!(queued, ["A shorter message"]);
}

#[tokio::test]
async fn resending_any_subset_after_reconnecting_never_duplicates_or_reorders_messages() {
    let words = ["first", "second", "first"];
    for retries in 0..1 << words.len() {
        let (chat, mut viewer, destination) = chat_with_a_queue().await;
        for (index, text) in words.iter().enumerate() {
            send(&viewer, &message(&destination, &index.to_string(), text)).await;
        }
        let (_, queued) = answered_and_waiting(&mut viewer, words.len(), words.len()).await;
        assert_eq!(queued, words);
        drop(viewer);
        let mut again = chat.attach("sam".into(), "Sam".into()).await.unwrap();
        let mut expected = Vec::new();
        for index in (0..words.len()).rev() {
            if retries & (1 << index) != 0 {
                send(
                    &again,
                    &message(&destination, &index.to_string(), words[index]),
                )
                .await;
                expected.push((index.to_string(), None));
            }
        }
        send(&again, &message(&destination, "new", "last")).await;
        expected.push(("new".to_owned(), None));
        let (heard, queued) =
            answered_and_waiting(&mut again, expected.len(), words.len() + 1).await;
        assert_eq!(heard, expected);
        assert_eq!(queued, ["first", "second", "first", "last"]);
    }
}

#[tokio::test]
async fn a_message_with_too_long_an_id_is_refused() {
    let (_chat, mut viewer, destination) = chat_with_a_queue().await;

    send(
        &viewer,
        &message(
            &destination,
            &"x".repeat(MOST_MESSAGE_ID + 1),
            "Keep this id",
        ),
    )
    .await;
    send(&viewer, &message(&destination, "m", "Fix the login test")).await;

    let (heard, queued) = answered_and_waiting(&mut viewer, 1, 1).await;
    assert_eq!(heard, [("m".to_owned(), None)]);
    assert_eq!(queued, ["Fix the login test"]);
}

#[test]
fn refused_starting_prompt_clears_given_so_it_remains_removable() {
    let mut play = Play::new(Box::new(Copilot::default()));
    play.more(copilot!("start"), &[]);
    let queued = play
        .chat
        .queue("hello".to_owned(), Some(sam()), vec![])
        .unwrap();
    let commands = play.agent.commands(&mut play.chat);
    play.follow();
    assert!(play.view.queued[0].starting);
    assert_eq!(play.view.queued[0].given, Some(ChatGiven::Turn));

    play.take(&json!({"k": "did", "n": commands[0]["n"], "error": "rate limited"}));
    play.follow();
    assert_eq!(play.view.queued.len(), 1);
    assert_eq!(play.view.queued[0].id, queued);
    assert!(!play.view.queued[0].starting);
    assert_eq!(play.view.queued[0].given, None);
    assert_eq!(play.view.queued[0].refused.as_deref(), Some("rate limited"));
    assert_eq!(play.view.now, None);

    let mut lost_play = Play::new(Box::new(Copilot::default()));
    lost_play.more(copilot!("start"), &[]);
    let id = lost_play
        .chat
        .queue("reconnect me".to_owned(), Some(sam()), vec![])
        .unwrap();
    drop(lost_play.agent.commands(&mut lost_play.chat));
    lost_play.follow();
    assert!(lost_play.view.queued[0].starting);
    assert_eq!(lost_play.view.queued[0].given, Some(ChatGiven::Turn));
    drop(lost_play.agent.lost(&mut lost_play.chat));
    lost_play.follow();
    assert_eq!(lost_play.view.queued[0].id, id);
    assert!(!lost_play.view.queued[0].starting);
    assert_eq!(lost_play.view.queued[0].given, None);
}
