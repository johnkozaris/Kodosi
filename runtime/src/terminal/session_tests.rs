use super::super::{
    BlockedKind, Picture, ProgramState, ProgramStatus, TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
    TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
};
use super::*;

async fn shell(
    script: &str,
) -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let services =
        crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1);
    shell_with(script, services).await
}

async fn shell_with(
    script: &str,
    services: crate::canvas::CanvasServices,
) -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let root = tempfile::tempdir().expect("temporary cwd");
    let directory = kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd");
    let (changes, receiver) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from("/bin/sh"),
        vec!["-c".to_owned(), script.to_owned()],
        directory.clone(),
        None,
        None,
        Vec::new(),
        Default::default(),
        CanvasHandle::spawn(Uuid::now_v7(), &std::env::temp_dir(), services),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        directory.join("files"),
        changes,
    )
    .await
    .expect("real shell");
    (session, receiver, root)
}

async fn wait_text(subscription: &mut Subscription, text: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let frame = subscription
                .data
                .recv()
                .await
                .expect("terminal data before marker");
            bytes.extend_from_slice(&frame.bytes);
            if bytes.windows(text.len()).any(|window| window == text) {
                break;
            }
        }
    })
    .await;
    assert!(outcome.is_ok(), "missing {text:?}; received {bytes:?}");
    bytes
}

#[tokio::test]
async fn launch_exposes_its_terminal_context_and_preserves_terminal_setup() {
    let (session, mut changes, root) = shell(
        r#"while [ ! -f ready ]; do sleep 0.01; done
printf '%s' "${KODOSI_SESSION_ID-}" > session-id
printf '%s %s %s %s' "$TERM" "${TERM_PROGRAM-}" "${TERM_PROGRAM_VERSION-}" "${KODOSI_VERSION-}" > term
pwd -P > cwd
stty size > size
stty -echo
printf LAUNCH-READY
exec /bin/cat"#,
    )
    .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    std::fs::write(root.path().join("ready"), b"").expect("release shell");
    wait_text(&mut subscription, b"LAUNCH-READY").await;
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b"launch-input\n"),
        )
        .expect("input");
    wait_text(&mut subscription, b"launch-input").await;
    session.close().await.expect("close");

    let marker = std::fs::read_to_string(root.path().join("session-id")).expect("terminal context");
    let actual = Uuid::parse_str(&marker).expect("a terminal identifier");
    let ended = tokio::time::timeout(Duration::from_secs(2), async {
        while let Some(change) = changes.recv().await {
            if let SessionChange::Ended { id, .. } = change {
                return id;
            }
        }
        panic!("terminal ended without its identity");
    })
    .await
    .expect("terminal completion");
    assert_eq!(actual, ended);
    assert_eq!(
        std::fs::read_to_string(root.path().join("term")).expect("terminal type"),
        format!(
            "xterm-256color ghostty 1.4.1-dev {}",
            crate::PRODUCT_VERSION
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("cwd")).expect("working directory"),
        format!(
            "{}\n",
            kodosi_os::fs::canonicalize(root.path())
                .expect("canonical cwd")
                .display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("size")).expect("terminal size"),
        "32 120\n"
    );
}

async fn remote_control(
    session: &TerminalSession,
    connection_id: Uuid,
    authorization: &CancellationToken,
    control: TerminalControl,
) {
    let (reply, result) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Control {
            connection_id,
            control,
            authorization: authorization.clone(),
            reply,
        })
        .await
        .expect("host request");
    result
        .await
        .expect("control reply")
        .expect("accepted control");
}

#[tokio::test]
async fn canceled_host_authorization_cannot_resize_focus_or_close() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let subscription = session.subscribe().await.expect("subscribe");
    let authorization = CancellationToken::new();
    authorization.cancel();
    let connection_id = Uuid::now_v7();
    for control in [
        TerminalControl::Close,
        TerminalControl::Focus { focused: true },
        TerminalControl::Resize {
            size: ViewSize::new(10, 10, [0; 4]).expect("size"),
            claim: true,
        },
    ] {
        let (reply, result) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Control {
                connection_id,
                control,
                authorization: authorization.clone(),
                reply,
            })
            .await
            .expect("host request");
        assert!(result.await.expect("rejection").is_err());
    }
    assert_eq!(
        session
            .checkpoint(subscription.connection_id)
            .await
            .expect("checkpoint")
            .checkpoint
            .size(),
        TerminalSize::default()
    );
    session.close().await.expect("close");
}

#[tokio::test]
async fn resize_checkpoint_precedes_bootstrap_barrier_at_the_same_output_cut() {
    let (session, _changes, _root) = shell("sleep 30").await;
    let subscription = session.subscribe().await.expect("subscribe");
    let mut output = session.output();
    let size = ViewSize::new(16, 48, [0; 4]).expect("size");
    session
        .resize(subscription.connection_id, size, true)
        .await
        .expect("resize");
    let request_id = Uuid::now_v7();
    let (reply, result) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Bootstrap {
            request_id,
            history: true,
            image_data_bytes: TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
            reply,
        })
        .await
        .expect("bootstrap");
    let cut = result.await.expect("bootstrap reply").expect("cut");
    let mut resized = false;
    loop {
        match output.recv().await.expect("ordered frame") {
            PublishedFrame::Resize {
                rows,
                cols,
                cell,
                at_sequence,
            } => {
                assert_eq!((rows, cols), (size.grid.rows(), size.grid.cols()));
                assert_eq!(cell, CellPixels::default());
                assert_eq!(at_sequence, cut.next_sequence);
                resized = true;
            }
            PublishedFrame::BootstrapBarrier {
                request_id: received,
            } if received == request_id => {
                assert!(resized);
                break;
            }
            PublishedFrame::Raw { .. } | PublishedFrame::Metadata(_) => {}
            _ => panic!("unexpected publication frame"),
        }
    }
    session.close().await.expect("close");
}

#[tokio::test]
async fn taking_over_an_identical_grid_keeps_the_display_steady_and_transfers_ownership() {
    let (session, _changes, _root) = shell("sleep 30").await;
    let first = session.subscribe().await.unwrap();
    let second = session.subscribe().await.unwrap();
    let size = ViewSize::new(16, 48, [0; 4]).unwrap();
    session
        .resize(first.connection_id, size, true)
        .await
        .unwrap();
    let mut output = session.output();
    session
        .resize(second.connection_id, size, true)
        .await
        .unwrap();
    let smaller = ViewSize::new(14, 48, [0; 4]).unwrap();
    assert!(
        session
            .resize(first.connection_id, smaller, false)
            .await
            .is_err()
    );
    session
        .resize(second.connection_id, smaller, false)
        .await
        .unwrap();
    loop {
        if let PublishedFrame::Resize { rows, .. } = output.recv().await.unwrap() {
            assert_eq!(rows, 14);
            break;
        }
    }
    session.close().await.unwrap();
}

#[tokio::test]
async fn a_remote_bootstrap_holds_image_pixels_up_to_its_budget() {
    let (width, height) = (1100, 1000);
    let mut compressed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut compressed, &vec![0x7f; width * height * 4]).expect("compress");
    let payload = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        compressed.finish().expect("compressed image"),
    );
    let (session, _changes, root) =
        shell("while [ ! -f image ]; do sleep 0.01; done; cat image; printf IMAGE-SHOWN; sleep 30")
            .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    let size = ViewSize::new(20, 80, [640, 320, 8, 16]).expect("size");
    session
        .resize(subscription.connection_id, size, true)
        .await
        .expect("resize");
    let staged = root.path().join("image.new");
    std::fs::write(
        &staged,
        format!("\x1b_Ga=T,f=32,o=z,s={width},v={height},i=1,q=2;{payload}\x1b\\"),
    )
    .expect("image");
    std::fs::rename(&staged, root.path().join("image")).expect("show image");
    wait_text(&mut subscription, b"IMAGE-SHOWN").await;

    let local = session
        .checkpoint(subscription.connection_id)
        .await
        .expect("local checkpoint");
    let _publication = session.output();
    let mut remote = Vec::new();
    for image_data_bytes in [
        TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES,
        TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES,
    ] {
        let (reply, result) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Bootstrap {
                request_id: Uuid::now_v7(),
                history: true,
                image_data_bytes,
                reply,
            })
            .await
            .expect("bootstrap");
        let cut = result
            .await
            .expect("bootstrap reply")
            .expect("remote checkpoint");
        remote.push(cut.checkpoint.snapshot().len());
    }

    assert!(local.checkpoint.snapshot().len() > width * height * 4);
    assert!(remote[0] < 64 * 1024);
    assert!(remote[1] > width * height * 4);
    session.close().await.expect("close");
}

fn real_terminal() -> (LocalActor, tempfile::TempDir) {
    let root = tempfile::tempdir().expect("cwd");
    let directory = kodosi_os::fs::canonicalize(root.path()).expect("canonical");
    let emulator =
        SessionTerminalHandle::spawn(TerminalSize::default(), Vec::new(), TerminalLook::Dark)
            .expect("emulator");
    let (pty, reader) = KodosiPty::spawn_program(
        Path::new("/bin/sh"),
        &["-c".to_owned(), "stty raw -echo; exec /bin/cat".to_owned()],
        directory.to_str(),
        32,
        120,
        &[],
        None,
    )
    .expect("pty");
    let (_commands, command_rx) = mpsc::channel(1);
    let (_host, host_rx) = mpsc::channel(1);
    let (output, _) = broadcast::channel(16);
    let (changes, _) = mpsc::channel(16);
    let (completed, _) = watch::channel(None);
    let canvas = CanvasHandle::spawn(
        Uuid::now_v7(),
        &std::env::temp_dir(),
        crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
    );
    let chat = SessionChat::alone().handle;
    let actor = LocalActor {
        id: Uuid::now_v7(),
        incarnation: Uuid::now_v7(),
        pty,
        reader,
        emulator,
        commands: command_rx,
        host: host_rx,
        output,
        changes,
        cancellation: CancellationToken::new(),
        completed,
        input_budget: Arc::new(Semaphore::new(MOST_WAITING_INPUT)),
        subscribers: Subscribers::default(),
        queue: VecDeque::new(),
        views: Views::default(),
        typed_at: None,
        line: None,
        resume: None,
        size: TerminalSize::default(),
        cell: CellPixels::default(),
        sequence: 0,
        host_stop_reply: None,
        program: None,
        account: None,
        agent: RunningAgent::default(),
        clear_line: "\x05\x15",
        shell: "zsh".to_owned(),
        start: None,
        typed_line: None,
        output_at: None,
        prompt: false,
        viewers: crate::canvas::Viewers::of(canvas.clone()),
        local_view: false,
        presence_due: false,
        working_directory: directory.clone(),
        repository_directory: None,
        observed_directory: None,
        title: None,
        published_title: None,
        status: ProgramStatusRecords::default(),
        status_program: None,
        published_status: None,
        contexts: Contexts::default(),
        published_context: None,
        canvas: canvas.clone(),
        canvas_state: canvas.state(),
        canvas_due: false,
        published_canvas: CanvasView::default(),
        screen_state: watch::channel(ScreenState::default()).1,
        chat_linked: chat.linked(),
        published_chat: (None, 0, None),
        chat,
        host_look: watch::channel(TerminalLook::Dark).1,
        look: TerminalLook::Dark,
        files: std::env::temp_dir().join(Uuid::now_v7().to_string()),
        saving: JoinSet::new(),
        stopped: false,
        rested: false,
        branch_changes: None,
        metadata_dirty: false,
        next_program_check: tokio::time::Instant::now(),
        next_refresh: tokio::time::Instant::now(),
    };
    (actor, root)
}

#[tokio::test]
async fn a_dropped_terminal_view_releases_its_size_and_presence_without_unsubscribe() {
    let (mut actor, _root) = real_terminal();
    actor.viewers.reset(Some("owner".to_owned()));
    let (reply, result) = oneshot::channel();
    actor.command(Request::Subscribe(reply)).await;
    let view = result.await.unwrap().unwrap();
    let connection = view.connection_id;
    let size = ViewSize {
        grid: actor.size,
        cell: None,
    };
    let (reply, result) = oneshot::channel();
    actor.local_resize(connection, size, true, reply).await;
    result.await.unwrap().unwrap();
    assert!(actor.local_view && actor.views.size_holder().is_some());

    drop(view);
    assert!(actor.maintain().await.is_none());
    assert!(actor.views.size_holder().is_none());
    assert!(
        actor.views.wanted(Controller::Local(connection)).is_none(),
        "a dead view keeps its resize request"
    );
    assert!(actor.connected_users().is_empty());
    actor.cancellation.cancel();
    actor.run().await;
}

#[tokio::test]
async fn a_full_queue_does_not_forget_who_views_the_terminal() {
    let (mut actor, _root) = real_terminal();
    let (changes, mut heard) = mpsc::channel(1);
    let id = actor.id;
    assert!(changes.try_send(SessionChange::Bell { id }).is_ok());
    actor.changes = changes;
    let connected = HostRequest::Connected {
        connection_id: Uuid::now_v7(),
        user_id: "ana".to_owned(),
        device_id: "phone".to_owned(),
        lifetime: CancellationToken::new(),
    };
    assert!(actor.host_request(connected).await.is_none());
    assert!(matches!(
        heard.recv().await,
        Some(SessionChange::Bell { .. })
    ));
    assert!(actor.maintain().await.is_none());
    assert!(matches!(
        heard.recv().await,
        Some(SessionChange::Presence { users, .. }) if users == ["ana"]
    ));
    actor.cancellation.cancel();
    drop(heard);
    actor.run().await;
}

#[tokio::test]
async fn a_cancelled_connection_cannot_keep_the_owner_out_of_its_canvas() {
    let (mut actor, _root) = real_terminal();
    let views = &mut actor.viewers;
    views.reset(Some("owner".to_owned()));
    let lifetime = CancellationToken::new();
    for _ in 0..crate::protocol::TERMINAL_VIEWERS_MOST {
        assert!(views.connect(
            Uuid::now_v7(),
            "guest".into(),
            "device".into(),
            lifetime.child_token()
        ));
    }
    let id = Uuid::now_v7();
    let connect = |views: &mut crate::canvas::Viewers| {
        views.connect(id, "owner".into(), "desk".into(), CancellationToken::new())
    };
    assert!(!connect(views));
    lifetime.cancel();
    assert!(connect(views));
    assert!(views.owns(id));
    actor.cancellation.cancel();
    actor.run().await;
}

#[tokio::test]
async fn revoked_pending_input_is_discarded_before_a_real_pty_write() {
    let (mut actor, _root) = real_terminal();
    let authorization = CancellationToken::new();
    actor
        .enqueue(
            Bytes::from_static(b"REVOKED\n"),
            Some(authorization.clone()),
        )
        .expect("queued input");
    authorization.cancel();
    assert!(actor.pending_input().is_none());
    assert!(actor.queue.is_empty());
    assert_eq!(actor.input_budget.available_permits(), MOST_WAITING_INPUT);
    actor
        .enqueue(Bytes::from_static(b"ALLOWED\n"), None)
        .expect("allowed input");
    let mut captured = Vec::new();
    let mut buffer = [0_u8; 4096];
    tokio::time::timeout(Duration::from_secs(2), async {
        while !captured.windows(7).any(|slice| slice == b"ALLOWED") {
            let input = actor.pending_input();
            match actor
                .reader
                .transfer(&mut buffer, input.as_deref())
                .await
                .expect("pty transfer")
            {
                Transfer::Wrote(count) => actor.wrote(count),
                Transfer::Read(count) => {
                    assert!(count > 0);
                    captured.extend_from_slice(&buffer[..count]);
                }
            }
        }
    })
    .await
    .expect("allowed output");
    assert!(!captured.windows(7).any(|slice| slice == b"REVOKED"));
    actor.cancellation.cancel();
    actor.run().await;
}

async fn connect_friend_and_owner(session: &TerminalSession) -> (Uuid, Uuid) {
    let owner = Uuid::now_v7().to_string();
    session
        .host_requests
        .send(HostRequest::ResetPresence {
            owner: Some(owner.clone()),
        })
        .await
        .expect("owner");
    let (friend_view, owner_view) = (Uuid::now_v7(), Uuid::now_v7());
    for (connection_id, user_id) in [
        (friend_view, Uuid::now_v7().to_string()),
        (owner_view, owner),
    ] {
        session
            .host_requests
            .send(HostRequest::Connected {
                connection_id,
                user_id,
                device_id: Uuid::now_v7().to_string(),
                lifetime: CancellationToken::new(),
            })
            .await
            .expect("viewer");
    }
    (friend_view, owner_view)
}

#[tokio::test]
async fn only_a_device_of_the_owner_tells_the_host_that_the_terminal_was_seen() {
    let (session, mut changes, _root) = shell("exec /bin/cat").await;
    let (friend_view, owner_view) = connect_friend_and_owner(&session).await;
    let seen = |changes: &mut mpsc::Receiver<SessionChange>| {
        std::iter::from_fn(|| changes.try_recv().ok())
            .filter(|change| matches!(change, SessionChange::Seen { .. }))
            .count()
    };
    let authorization = CancellationToken::new();
    remote_control(&session, friend_view, &authorization, TerminalControl::Seen).await;
    assert_eq!(seen(&mut changes), 0);
    remote_control(&session, owner_view, &authorization, TerminalControl::Seen).await;
    assert_eq!(seen(&mut changes), 1);
    session.close().await.expect("close");
}

#[tokio::test]
async fn only_a_device_of_the_owner_puts_this_computers_screen_on_the_canvas_or_watches_it() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let (friend_view, owner_view) = connect_friend_and_owner(&session).await;
    let not_the_owner = text!("Only the devices of this computer's owner watch its screen.");
    let unavailable = text!("This computer cannot share its screen.");
    for (connection_id, refusal) in [(friend_view, &not_the_owner), (owner_view, &unavailable)] {
        let (reply, shown) = oneshot::channel();
        session
            .host_requests
            .send(HostRequest::Control {
                connection_id,
                control: TerminalControl::Canvas {
                    request: crate::canvas::CanvasRequest::ShowScreen,
                },
                authorization: CancellationToken::new(),
                reply,
            })
            .await
            .expect("request");
        assert_eq!(shown.await.expect("reply").err().as_ref(), Some(refusal));
    }
    let (reply, opened) = oneshot::channel();
    session
        .host_requests
        .send(HostRequest::Document {
            connection_id: friend_view,
            key: crate::canvas::SCREEN_PIPE.to_owned(),
            name: "Friend".to_owned(),
            reply,
        })
        .await
        .expect("pipe");
    assert_eq!(opened.await.expect("reply").err(), Some(not_the_owner));
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_program_on_this_computer_never_watches_its_screen() {
    let (session, _changes, _root) = shell("exec /bin/cat").await;
    let opened = session
        .canvas
        .document(
            crate::canvas::SCREEN_PIPE,
            Uuid::now_v7().to_string(),
            Uuid::now_v7().to_string(),
            "Ana".to_owned(),
            Some(crate::desktop::Viewer::Local),
        )
        .await;
    assert_eq!(
        opened.err(),
        Some(text!(
            "Only the other devices of this computer's owner watch its screen."
        ))
    );
    session.close().await.expect("close");
}

async fn next_status(changes: &mut mpsc::Receiver<SessionChange>) -> Option<ProgramStatus> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(SessionChange::Status { status, .. }) = changes.recv().await {
                break status;
            }
        }
    })
    .await
    .expect("program status change")
}

#[tokio::test]
async fn meeting_notes_cannot_answer_a_question_or_go_to_a_different_agent() {
    use crate::agents::Agent;
    let (session, mut changes, _root) =
        shell("printf '\\033]7501;state=blocked:kind=permission:app=codex\\007'; exec /bin/cat")
            .await;
    next_status(&mut changes).await.expect("waiting");
    let request = Bytes::from_static(b"write meeting notes");
    assert!(matches!(
        session
            .prompt(request.clone(), Agent::Claude, Uuid::now_v7())
            .await,
        Err(Error::Stale)
    ));
    assert!(matches!(
        session.prompt(request, Agent::Codex, Uuid::now_v7()).await,
        Err(Error::Text(_))
    ));
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_delayed_agent_can_tell_the_end_of_a_message_from_enter() {
    let (session, mut changes, _root) = shell(
        "stty raw -echo; printf '\\033[?2004h\\033]7501;state=idle:app=codex\\007'; exec /bin/cat",
    )
    .await;
    next_status(&mut changes).await.expect("ready");
    let mut viewer = session.subscribe().await.expect("subscribe");
    let connection = Uuid::now_v7();
    let authorization = CancellationToken::new();
    let delivery = Uuid::now_v7();
    for text in ["[Kodosi] Remote", "\r"] {
        remote_control(
            &session,
            connection,
            &authorization,
            TerminalControl::Message {
                delivery,
                text: text.to_owned(),
            },
        )
        .await;
    }
    assert_eq!(
        wait_text(&mut viewer, b"\r").await,
        b"\x1b[200~[Kodosi] Remote\x1b[201~\r"
    );
    let delivery = Uuid::now_v7();
    session
        .message(Bytes::from_static(b"[Kodosi] Local"), delivery)
        .await
        .expect("message");
    assert!(matches!(
        session
            .message(Bytes::from_static(b"\r"), Uuid::now_v7())
            .await,
        Err(Error::EnterHeld)
    ));
    session
        .message(Bytes::from_static(b"\r"), delivery)
        .await
        .expect("Enter");
    assert_eq!(
        wait_text(&mut viewer, b"\r").await,
        b"\x1b[200~[Kodosi] Local\x1b[201~\r"
    );
    session.close().await.expect("close");
}

#[tokio::test]
async fn typing_in_a_restored_session_cancels_its_automatic_enter() {
    let (session, mut changes, _root) =
        shell("printf '\\033]7501;state=idle:app=claude-code\\007'; exec /bin/cat").await;
    let mut viewer = session.subscribe().await.expect("subscribe");
    let resume = session.await_resume().expect("arm continuation");
    next_status(&mut changes).await.expect("ready");
    let delivery = Uuid::now_v7();
    session
        .resume_input(Bytes::from_static(b"Continue"), resume.clone(), delivery)
        .await
        .expect("initial line");
    session
        .input(viewer.connection_id, Bytes::from_static(b" editing"))
        .expect("input");
    wait_text(&mut viewer, b"Continue editing").await;
    assert!(resume.is_cancelled());
    assert!(
        session
            .resume_input(Bytes::from_static(b"\r"), resume, delivery)
            .await
            .is_err()
    );
    session.close().await.expect("close");
}

#[tokio::test]
async fn a_program_status_report_reaches_the_host_and_the_people_who_view_the_terminal() {
    let (session, mut changes, _root) = shell(
        "printf '\\033]7501;state=blocked:kind=permission:app=claude-code:msg=QWxsb3c/\\007'; exec /bin/cat",
    )
    .await;
    let mut output = session.output();
    let expected = ProgramStatus {
        state: ProgramState::Blocked,
        kind: Some(BlockedKind::Permission),
        progress: None,
        title: None,
        message: Some("Allow?".to_owned()),
    };
    assert_eq!(next_status(&mut changes).await, Some(expected.clone()));
    let metadata = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(PublishedFrame::Metadata(metadata)) = output.recv().await
                && metadata.status.is_some()
            {
                break metadata;
            }
        }
    })
    .await
    .expect("metadata for viewers");
    assert_eq!(metadata.status, Some(expected));
    assert!(metadata.is_valid());
    session.close().await.expect("close");
}

async fn next_prompt(changes: &mut mpsc::Receiver<SessionChange>) -> bool {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(SessionChange::Prompt { prompt, .. }) = changes.recv().await {
                break prompt;
            }
        }
    })
    .await
    .expect("prompt change")
}

#[tokio::test]
async fn a_command_runs_only_while_the_shell_is_at_its_prompt() {
    let root = tempfile::tempdir().expect("temp cwd");
    let (changes, mut changes_receiver) = mpsc::channel(128);
    let session = TerminalSession::spawn(
        Uuid::now_v7(),
        Uuid::now_v7(),
        PathBuf::from("/bin/sh"),
        vec!["-i".to_owned()],
        kodosi_os::fs::canonicalize(root.path()).expect("canonical cwd"),
        None,
        None,
        Vec::new(),
        Default::default(),
        CanvasHandle::spawn(
            Uuid::now_v7(),
            &std::env::temp_dir(),
            crate::canvas::CanvasServices::new(&std::env::temp_dir(), true, watch::channel(None).1),
        ),
        SessionChat::alone(),
        watch::channel(TerminalLook::Dark).1,
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        changes,
    )
    .await
    .expect("interactive shell");
    assert!(next_prompt(&mut changes_receiver).await);

    let subscription = session.subscribe().await.expect("subscribe");
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b": half typed "),
        )
        .expect("input");
    session
        .run("printf '\\033]7501;state=done:msg=UmFu\\007'".to_owned())
        .await
        .expect("run at the prompt");
    assert_eq!(
        next_status(&mut changes_receiver)
            .await
            .and_then(|status| status.message),
        Some("Ran".to_owned())
    );

    session
        .run("sleep 30".to_owned())
        .await
        .expect("start a program");
    assert!(!next_prompt(&mut changes_receiver).await);
    assert!(session.run("printf no".to_owned()).await.is_err());
    session.close().await.expect("close");
    drop(session);
}

#[tokio::test]
async fn input_stays_whole_and_in_order_when_its_caller_stops_waiting() {
    let (session, _changes, root) = shell(
        "read -r start; stty raw -echo; printf READY; head -c 65540 > received; printf RECEIVED; exec /bin/cat",
    )
    .await;
    let mut subscription = session.subscribe().await.unwrap();
    session
        .write_input(subscription.connection_id, Bytes::from_static(b"start\n"))
        .await
        .unwrap();
    wait_text(&mut subscription, b"READY").await;
    let first = Bytes::from(vec![b'x'; 65_536]);
    drop(session.write_input(subscription.connection_id, first.clone()));
    session
        .write_input(subscription.connection_id, Bytes::from_static(b"tail"))
        .await
        .unwrap();
    wait_text(&mut subscription, b"RECEIVED").await;
    let mut expected = first.to_vec();
    expected.extend_from_slice(b"tail");
    assert_eq!(
        std::fs::read(root.path().join("received")).unwrap(),
        expected
    );
    drop(subscription);
    session.close().await.unwrap();
}

#[tokio::test]
async fn a_pasted_picture_is_kept_once_and_its_path_and_those_of_files_go_in_as_the_program_asked()
{
    let (session, _changes, _root) = shell(
        r"read -r start; stty raw -echo
printf '\033[?2004hPASTE-READY'
exec /bin/cat",
    )
    .await;
    let mut subscription = session.subscribe().await.expect("subscribe");
    session
        .write_input(subscription.connection_id, Bytes::from_static(b"start\n"))
        .await
        .expect("release shell");
    wait_text(&mut subscription, b"PASTE-READY").await;
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.resize(70_000, 5);
    let picture = Picture::new(Bytes::from(bytes.clone())).expect("picture");
    session
        .paste(vec![picture.clone().into_file()], vec![], String::new())
        .await
        .expect("pasted picture");
    let echoed = wait_text(&mut subscription, b"\x1b[201~").await;
    let start = echoed
        .windows(6)
        .position(|window| window == b"\x1b[200~")
        .expect("bracketed paste")
        + 6;
    let end = start
        + echoed[start..]
            .windows(6)
            .position(|window| window == b"\x1b[201~")
            .expect("end of the paste");
    let path = PathBuf::from(std::str::from_utf8(&echoed[start..end]).expect("pasted path"));
    assert_eq!(
        path.file_name().and_then(|name| name.to_str()),
        Some(picture.clone().into_file().name.as_str())
    );
    assert_eq!(std::fs::read(&path).expect("saved picture"), bytes);
    session
        .paste(vec![picture.into_file()], vec![], String::new())
        .await
        .expect("pasted again");
    wait_text(&mut subscription, path.to_str().expect("path").as_bytes()).await;
    session
        .paste(
            vec![],
            vec![
                PathBuf::from("/work/A plan.md"),
                PathBuf::from("/work/notes.txt"),
            ],
            "two\nlines".into(),
        )
        .await
        .expect("pasted files");
    wait_text(
        &mut subscription,
        b"\x1b[200~/work/A\\ plan.md /work/notes.txt two\nlines\x1b[201~",
    )
    .await;
    session.close().await.expect("close");
    assert!(
        path.exists(),
        "the files outlive the terminal: a session that comes back after a restart of the host keeps them"
    );
}
