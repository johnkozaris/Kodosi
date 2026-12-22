use super::*;

struct RemoteChat {
    pipe: OpenDocument,
    requests: mpsc::Receiver<crate::network::TestRemoteRequest>,
    frames: mpsc::Sender<Vec<u8>>,
    changes: mpsc::Receiver<SessionChange>,
    _view: (Subscription, mpsc::Sender<crate::network::RemoteUpdate>),
}

async fn open_chat(runtime: &mut Runtime) -> RemoteChat {
    let changes = changes_of(runtime);
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, mut requests, updates) = open_view(runtime, &remote).await;
    let mut pipe = open_pipe(runtime, remote.id, crate::chat::CHAT_PIPE);
    attempt_finished(runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut pipe).await.event.kind(), "document.opened");
    RemoteChat {
        pipe,
        requests,
        frames,
        changes,
        _view: (view, updates),
    }
}

async fn send_message(
    runtime: &mut Runtime,
    chat: &OpenDocument,
    (id, picture): (&str, &str),
    requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>,
) -> (String, String, String, Vec<u8>) {
    use base64::Engine as _;
    let request = Uuid::now_v7().to_string();
    let send = Command::ChatSend {
        destination: Uuid::now_v7().to_string(),
        request_id: request.clone(),
        pipe: chat.pipe.to_string(),
        message_id: id.to_owned(),
        text: "What is on it?".to_owned(),
        prompt_for: None,
        literal: false,
        pictures: vec![picture.to_owned()],
        files: Vec::new(),
    };
    runtime.command(
        &as_client(runtime, send),
        chat.consumer,
        chat.lifetime.clone(),
        Origin::App,
    );
    complete_next_job(runtime).await;
    let mut frame = Vec::new();
    loop {
        frame.extend_from_slice(&pipe_part(requests).await);
        if let Ok(crate::chat::ChatRequest::Send {
            id,
            destination,
            pictures,
            ..
        }) = serde_json::from_slice(&frame)
        {
            let picture = base64::engine::general_purpose::STANDARD
                .decode(&pictures[0])
                .unwrap();
            return (request, id, destination, picture);
        }
    }
}

fn sent(id: &str, destination: &str, refusal: Option<crate::text::Text>) -> Vec<u8> {
    serde_json::to_vec(&crate::chat::ChatFrame::Sent {
        id: id.to_owned(),
        destination: destination.to_owned(),
        refusal,
    })
    .unwrap()
}

async fn chat_answer(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    loop {
        let event = events.recv().await.unwrap();
        if event.event.request_id() == Some(request) {
            let mut event = serde_json::to_value(event).unwrap();
            crate::text::render(&mut event, crate::text::Language::English);
            return event;
        }
    }
}

#[tokio::test]
async fn a_saved_prompt_is_bound_to_the_chosen_session_incarnation() {
    let (mut runtime, _root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let recipient = runtime
        .remotes
        .values()
        .next()
        .unwrap()
        .incarnation_id
        .clone();
    let destination = Uuid::now_v7().to_string();
    let send = |incarnation_id| Command::ChatSend {
        destination: destination.clone(),
        request_id: Uuid::now_v7().to_string(),
        pipe: chat.pipe.pipe.to_string(),
        message_id: "note".into(),
        text: "  one\n  two ".into(),
        literal: false,
        prompt_for: Some(crate::protocol::PromptRecipient {
            agent: crate::agents::Agent::Copilot,
            incarnation_id,
        }),
        pictures: Vec::new(),
        files: Vec::new(),
    };
    assert!(matches!(
        runtime.send_to_chat(&send(Uuid::now_v7().to_string())),
        Err(Error::Stale)
    ));
    assert!(chat.requests.try_recv().is_err());
    runtime.send_to_chat(&send(recipient)).unwrap();
    let frame = pipe_part(&mut chat.requests).await;
    assert_eq!(
        serde_json::from_slice::<Value>(&frame).unwrap(),
        json!({
            "do":"send", "destination":destination, "id":"note", "promptFor":"copilot", "text":"  one\n  two "
        })
    );
}

#[tokio::test]
async fn a_message_leaves_without_where_its_photo_was_taken_and_its_app_hears_what_the_chat_did() {
    use crate::terminal::picture_fixtures::{PHOTO, assert_bare};
    let (mut runtime, root) = registry_fixture();
    let RemoteChat {
        pipe: mut chat,
        mut requests,
        frames,
        mut changes,
        _view,
    } = open_chat(&mut runtime).await;
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, PHOTO).unwrap();
    let photo = photo.to_string_lossy().into_owned();
    let mut events = runtime.events.subscribe();

    let (request, taken, destination, sent_photo) =
        send_message(&mut runtime, &chat, ("a", &photo), &mut requests).await;
    assert_eq!(taken, "a");
    assert_bare(
        PHOTO,
        &crate::terminal::Picture::new(sent_photo.into()).unwrap(),
    );
    frames.send(sent(&taken, &destination, None)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert_eq!(
        chat_answer(&mut events, &request).await["type"],
        "chat.result"
    );

    let (request, refused, destination, _) =
        send_message(&mut runtime, &chat, ("b", &photo), &mut requests).await;
    let away = text!("The agent takes no messages now. Send it again once it is back.");
    frames
        .send(sent(&refused, &destination, Some(away.clone())))
        .await
        .unwrap();
    runtime.change(changes.recv().await.unwrap());
    let refusal = chat_answer(&mut events, &request).await;
    assert_eq!(refusal["type"], "chat.error");
    assert_eq!(refusal["cause"], "notSent");
    assert_eq!(refusal["message"], away.to_string());
    assert!(
        chat.events.try_recv().is_err(),
        "the app hears no frame of the answers"
    );

    let (request, _, _, _) = send_message(&mut runtime, &chat, ("c", &photo), &mut requests).await;
    drop(frames);
    pipe_ended(&mut runtime, &mut changes).await;
    runtime.expire_messages();
    assert_eq!(
        chat_answer(&mut events, &request).await["message"],
        "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
    );

    runtime.keep_pipes();
    attempt_finished(&mut runtime).await;
    pipe_opened(&mut requests).await;
    for id in ["c", "d"] {
        let (_, sent, _, _) = send_message(&mut runtime, &chat, (id, &photo), &mut requests).await;
        assert_eq!(
            sent, id,
            "the app says which message it sends again, and which is new"
        );
    }

    let mut send = serde_json::to_value(as_client(
        &runtime,
        Command::ChatSend {
            destination: Uuid::now_v7().to_string(),
            request_id: Uuid::now_v7().to_string(),
            pipe: chat.pipe.to_string(),
            message_id: "x".repeat(crate::chat::MOST_MESSAGE_ID + 1),
            text: "Keep this id".to_owned(),
            prompt_for: None,
            literal: false,
            pictures: Vec::new(),
            files: Vec::new(),
        },
    ))
    .unwrap();
    assert!(
        serde_json::from_value::<CommandEnvelope>(send.clone()).is_err(),
        "a message id is short"
    );
    send["messageId"] = json!("e");
    assert!(serde_json::from_value::<CommandEnvelope>(send).is_ok());
}

#[tokio::test]
async fn a_pasted_picture_leaves_without_where_it_was_taken_and_with_its_pixels() {
    use crate::terminal::picture_fixtures::{LOCATED, PHOTO, assert_bare};
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    for (name, picture) in [("photo.jpg", PHOTO), ("located.png", LOCATED)] {
        let path = root.path().join(name);
        std::fs::write(&path, picture).unwrap();
        let paste = Command::Paste {
            request_id: Uuid::now_v7().to_string(),
            session_id: remote.id.to_string(),
            expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
            pictures: vec![path.to_string_lossy().into_owned()],
            files: vec![],
            text: String::new(),
        };
        runtime.command(
            &as_client(&runtime, paste),
            Uuid::now_v7(),
            CancellationToken::new(),
            Origin::App,
        );
        let (sent, reply) = loop {
            if let crate::network::TestRemoteRequest::File { file, reply, .. } =
                requests.recv().await.expect("the picture")
            {
                break (file, reply);
            }
        };
        assert_bare(
            picture,
            &crate::terminal::Picture::new(sent.bytes).expect("a picture"),
        );
        reply.send(Ok(Some(sent.name.clone()))).unwrap();
        let Some(crate::network::TestRemoteRequest::Control {
            control: TerminalControl::Paste { names, .. },
            reply,
        }) = requests.recv().await
        else {
            panic!("expected the paste after storing the picture")
        };
        assert_eq!(names, [sent.name]);
        reply.send(Ok(json!({"accepted":true}))).unwrap();
        complete_next_job(&mut runtime).await;
    }
}

#[tokio::test]
async fn a_dosi_upload_only_uses_the_chosen_owners_canvas_and_wont_join_a_replacement_chat() {
    let (mut runtime, root) = registry_fixture();
    let mut remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let device = Uuid::now_v7().to_string();
    remote.host_device_id.clone_from(&device);
    sign_in(&mut runtime, true);
    let owner = runtime.scope.user.clone().unwrap();
    let _changes = changes_of(&mut runtime);
    let path = root.path().join("chosen.txt");
    std::fs::write(&path, "selected file").unwrap();
    let send = Command::DosiSend {
        request_id: Uuid::now_v7().to_string(),
        text: "Read this.".into(),
        context: None,
        device: Some(device),
        pictures: vec![],
        files: vec![path.to_string_lossy().into_owned()],
    };
    remote.dosi = true;
    let mut friend = remote.clone();
    friend.owner_user_id = Uuid::now_v7().to_string();
    remote.owner_user_id = owner;
    let (link, mut dosi_requests, _updates) =
        crate::network::test_remote_connection(remote.clone());
    install_remote(&mut runtime, link);
    runtime.jobs.shutdown().await;
    runtime.replace_remotes(vec![friend]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "never upload to a friend's computer"
    );
    remote.dosi = false;
    runtime.replace_remotes(vec![remote.clone()]);
    assert!(
        runtime.dosi_command(&send).is_err(),
        "never upload into an ordinary terminal"
    );
    remote.dosi = true;
    runtime.replace_remotes(vec![remote.clone()]);
    let mut events = runtime.events.subscribe();
    runtime.command(
        &as_client(&runtime, send.clone()),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    let (file, reply) = timeout(Duration::from_secs(5), async {
        loop {
            if let crate::network::TestRemoteRequest::File {
                file, to, reply, ..
            } = dosi_requests.recv().await.unwrap()
            {
                assert_eq!(to, crate::network::FileUse::Dosi);
                break (file, reply);
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(&file.bytes[..], b"selected file");
    runtime
        .dosi
        .renew(&mut crate::dosi::Output::default())
        .unwrap();
    reply.send(Ok(Some(file.sha256()))).unwrap();
    complete_next_job(&mut runtime).await;
    let error = timeout(Duration::from_secs(5), async {
        loop {
            let event = events.recv().await.unwrap();
            if let crate::EventBody::DosiError {
                request_id,
                message,
                cause,
                ..
            } = event.event
                && request_id == send.request_id()
            {
                assert_eq!(cause, Some(crate::protocol::ErrorCause::NotSent));
                break message;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(error, Error::Stale.text());
}

#[tokio::test]
async fn pasted_files_go_to_a_session_of_another_computer_one_after_the_other_a_photo_without_where_it_was_taken()
 {
    let (mut runtime, root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let files = [
        ("A plan.md", &b"# Plan"[..]),
        ("photo.jpg", crate::terminal::picture_fixtures::PHOTO),
    ];
    let paths = files
        .iter()
        .map(|(name, bytes)| {
            let path = root.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_string_lossy().into_owned()
        })
        .collect();
    let paste = Command::Paste {
        request_id: Uuid::now_v7().to_string(),
        session_id: remote.id.to_string(),
        expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
        files: paths,
        pictures: vec![],
        text: "Read these".into(),
    };
    runtime.command(
        &as_client(&runtime, paste),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    for (name, bytes) in files {
        let (file, to, reply) = loop {
            if let crate::network::TestRemoteRequest::File { file, to, reply } =
                requests.recv().await.expect("the file")
            {
                break (file, to, reply);
            }
        };
        assert_eq!(
            (file.name.as_str(), to),
            (name, crate::network::FileUse::Paste)
        );
        if name == "photo.jpg" {
            crate::terminal::picture_fixtures::assert_bare(
                bytes,
                &crate::terminal::Picture::new(file.bytes).expect("a picture"),
            );
        } else {
            assert_eq!(&file.bytes[..], bytes);
        }
        reply.send(Ok(Some(name.to_owned()))).unwrap();
    }
    let Some(crate::network::TestRemoteRequest::Control {
        control: TerminalControl::Paste { names, text },
        reply,
    }) = requests.recv().await
    else {
        panic!("expected one paste after both files")
    };
    assert_eq!(names, ["A plan.md", "photo.jpg"]);
    assert_eq!(text, "Read these");
    reply.send(Ok(json!({"accepted":true}))).unwrap();
    complete_next_job(&mut runtime).await;
}

#[tokio::test]
async fn a_message_sent_again_while_it_waits_goes_once_and_its_last_request_hears_the_chat() {
    let (mut runtime, root) = registry_fixture();
    let RemoteChat {
        pipe: chat,
        mut requests,
        frames,
        mut changes,
        _view,
    } = open_chat(&mut runtime).await;
    let photo = root.path().join("photo.jpg");
    std::fs::write(&photo, crate::terminal::picture_fixtures::PHOTO).unwrap();
    let photo = photo.to_string_lossy().into_owned();
    let mut events = runtime.events.subscribe();
    let (_, id, destination, _) =
        send_message(&mut runtime, &chat, ("a", &photo), &mut requests).await;

    let again = Uuid::now_v7().to_string();
    let send = Command::ChatSend {
        destination: destination.clone(),
        request_id: again.clone(),
        pipe: chat.pipe.to_string(),
        message_id: id.clone(),
        text: "What is on it?".to_owned(),
        prompt_for: None,
        literal: false,
        pictures: vec![photo],
        files: Vec::new(),
    };
    runtime.command(
        &as_client(&runtime, send),
        chat.consumer,
        chat.lifetime.clone(),
        Origin::App,
    );
    assert!(runtime.jobs.is_empty() && requests.try_recv().is_err());
    frames
        .send(sent(&id, &Uuid::now_v7().to_string(), None))
        .await
        .unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert!(events.try_recv().is_err());
    frames.send(sent(&id, &destination, None)).await.unwrap();
    runtime.change(changes.recv().await.unwrap());
    assert_eq!(
        chat_answer(&mut events, &again).await["type"],
        "chat.result"
    );
}

async fn chat_frame(chat: &mut OpenDocument) -> Value {
    use base64::Engine as _;
    let event = serde_json::to_value(heard(chat).await).unwrap();
    assert_eq!(event["type"], "document.frame");
    let data = base64::engine::general_purpose::STANDARD
        .decode(event["data"].as_str().unwrap())
        .unwrap();
    serde_json::from_slice(&data).unwrap()
}

#[tokio::test]
async fn the_app_gets_the_words_of_a_step_and_not_the_text_they_come_from() {
    use crate::chat::{
        ChatBody, ChatChange, ChatFrame, ChatItem, ChatTool, ChatUpdate, ToolKind, ToolState,
    };
    let (mut runtime, _root) = registry_fixture();
    let mut chat = open_chat(&mut runtime).await;
    let tool = ChatTool {
        name: "Bash".into(),
        kind: ToolKind::Command,
        state: ToolState::Done,
        target: "ls".into(),
        detail: None,
        pictures: vec![],
        picture_target: String::new(),
        words: Some(text!("ran {what}", what = "ls")),
        caption: None,
    };
    let item = ChatItem {
        id: "a".into(),
        at: 1,
        body: ChatBody::Tool {
            tool: Box::new(tool),
        },
    };
    let update = ChatUpdate {
        revision: 1,
        changes: vec![ChatChange::Item { item }],
        outline: None,
    };
    let frame = serde_json::to_vec(&ChatFrame::Update(update)).unwrap();
    chat.frames.send(frame).await.unwrap();
    let shown = chat_frame(&mut chat.pipe).await;
    assert_eq!(
        shown["update"]["changes"][0]["item"]["body"]["tool"]["words"],
        "ran ls"
    );
}

#[tokio::test]
async fn an_unsent_message_comes_before_its_conversation_and_only_to_the_app() {
    for origin in [Origin::App, Origin::Command, Origin::Device] {
        let (mut runtime, _root) = registry_fixture();
        let mut changes = changes_of(&mut runtime);
        let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
        let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
        let mut chat = open_pipe_as(&mut runtime, remote.id, crate::chat::CHAT_PIPE, origin);
        attempt_finished(&mut runtime).await;
        let frames = pipe_opened(&mut requests).await;
        assert_eq!(heard(&mut chat).await.event.kind(), "document.opened");

        let session_id = remote.id.to_string();
        let [first, second] = [&b"first"[..], b"second"].map(crate::hex::sha256_hex);
        let save = |key: &str, text: &str| Command::SaveDraft {
            request_id: Uuid::now_v7().to_string(),
            session_id: session_id.clone(),
            key: key.to_owned(),
            expected: None,
            draft: crate::protocol::ChatDraft {
                text: text.to_owned(),
                literal: true,
                quote: Some("Original".into()),
            },
        };
        let append = |text: &str| Command::AppendDraft {
            request_id: Uuid::now_v7().to_string(),
            session_id: session_id.clone(),
            key: first.clone(),
            text: text.to_owned(),
        };
        let (app, live) = joined(&mut runtime, Origin::App);
        for command in [save(&first, "/review\n  later"), append("Last words")] {
            runtime.command(
                &as_client(&runtime, command),
                app,
                live.clone(),
                Origin::App,
            );
        }
        if origin != Origin::App {
            for command in [save(&first, "changed"), append("from outside")] {
                let (consumer, lifetime) = (chat.consumer, chat.lifetime.clone());
                runtime.command(&as_client(&runtime, command), consumer, lifetime, origin);
            }
            while let Ok(event) = chat.events.try_recv() {
                assert_eq!(event.event.kind(), "chat.error");
            }
        }

        let names = |key: Option<&str>| json!({"update":{"revision":1,"changes":[{"change":"facts","facts":{"draftKey":key}}]}});
        // The words of a conversation, and the session's computer, cannot ask for a draft or write one.
        let says = json!({"update":{"revision":2,"changes":[{"change":"text","id":"a","text":names(Some(&second)).to_string()}]}});
        let fakes = json!({"draft":{"key":first,"draft":{"text":"from the host"}}});
        for (frame, draft) in [
            (
                json!({"snapshot":{"destination":"chat","revision":0,"state":"idle","facts":{"draftKey":first},"items":[]}}),
                Some((&first, "/review\n  later\nLast words")),
            ),
            (names(Some(&first)), None),
            (says, None),
            (names(None), None),
            (
                names(Some(&first)),
                Some((&first, "/review\n  later\nLast words")),
            ),
            (names(Some(&second)), Some((&second, ""))),
        ] {
            for sent in [&fakes, &frame] {
                frames
                    .send(serde_json::to_vec_pretty(sent).unwrap())
                    .await
                    .unwrap();
            }
            if let Some((key, text)) = draft.filter(|_| origin == Origin::App) {
                let named = changes.recv().await.unwrap();
                assert!(matches!(named, SessionChange::ChatNamed { .. }));
                runtime.change(named);
                let told = chat_frame(&mut chat).await;
                assert_eq!(told["draft"]["key"], **key);
                assert_eq!(told["draft"]["draft"]["text"], text);
                assert_eq!(
                    told["draft"]["draft"]["quote"].is_string(),
                    !text.is_empty()
                );
            }
            assert_eq!(chat_frame(&mut chat).await, frame);
        }
        assert!(changes.try_recv().is_err());
    }
}
