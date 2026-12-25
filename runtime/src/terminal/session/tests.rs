use std::path::Path;

use tokio::sync::oneshot;

use super::super::{
    CellPixels, ProgramState, ProgramStatus, Resize, SessionChange,
    TERMINAL_REMOTE_IMAGE_DATA_MAX_BYTES, TERMINAL_REMOTE_IMAGE_DATA_MIN_BYTES, TerminalSize,
    emulator::SessionTerminalHandle, mailbox::MOST_WAITING_INPUT,
};
use super::*;
use crate::network::TerminalControl;

async fn shell(
    script: &str,
) -> (
    TerminalSession,
    mpsc::Receiver<SessionChange>,
    tempfile::TempDir,
) {
    let root = tempfile::tempdir().expect("temporary cwd");
    let (new, changes) = NewSession::of("/bin/sh", &["-c", script], root.path());
    let session = TerminalSession::spawn(new).await.expect("real shell");
    (session, changes, root)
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
    let authorization = CancellationToken::new();
    authorization.cancel();
    let connection_id = Uuid::now_v7();
    for control in [
        TerminalControl::Close,
        TerminalControl::Focus { focused: true },
        TerminalControl::Resize {
            size: ViewSize::new(10, 10, CellPixels::default()).expect("size"),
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
            .subscribe()
            .await
            .expect("subscribe")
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
    let size = ViewSize::new(16, 48, CellPixels::default()).expect("size");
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
            PublishedFrame::Resize(Resize {
                rows,
                cols,
                cell,
                at_sequence,
            }) => {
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
    let size = ViewSize::new(
        20,
        80,
        CellPixels {
            width: 8,
            height: 16,
        },
    )
    .expect("size");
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

    let local = session.subscribe().await.expect("local checkpoint");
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

async fn real_terminal(
    changes: Option<mpsc::Sender<SessionChange>>,
) -> (TerminalSession, LocalActor, tempfile::TempDir) {
    let root = tempfile::tempdir().expect("cwd");
    let program = ["-c", "stty raw -echo; exec /bin/cat"];
    let (mut new, _) = NewSession::of("/bin/sh", &program, root.path());
    new.changes = changes.unwrap_or(new.changes);
    let (session, actor) = LocalActor::open(new).await.expect("real shell");
    (session, actor, root)
}

#[tokio::test]
async fn a_full_queue_does_not_forget_who_views_the_terminal() {
    let (changes, mut heard) = mpsc::channel(1);
    let bell = SessionChange::Here {
        id: Uuid::now_v7(),
        said: Said::Bell,
    };
    assert!(changes.try_send(bell).is_ok());
    let (_session, mut actor, _root) = real_terminal(Some(changes)).await;
    let connected = HostRequest::Connected {
        connection_id: Uuid::now_v7(),
        user_id: "ana".to_owned(),
        device_id: "phone".to_owned(),
        lifetime: CancellationToken::new(),
    };
    actor.host_request(connected).await;
    assert!(matches!(
        heard.recv().await,
        Some(SessionChange::Here {
            said: Said::Bell,
            ..
        })
    ));
    actor.record.ring();
    assert!(matches!(
        heard.recv().await,
        Some(SessionChange::Here {
            said: Said::News,
            ..
        })
    ));
    assert_eq!(actor.record.read().connected_users, ["ana"]);
    actor.ending.cancellation.cancel();
    drop(heard);
    actor.run().await;
}

#[tokio::test]
async fn a_cancelled_connection_cannot_keep_the_owner_out_of_its_canvas() {
    let (_session, mut actor, _root) = real_terminal(None).await;
    let views = &mut actor.viewers;
    views.reset(Some("owner".to_owned()));
    let lifetime = CancellationToken::new();
    for _ in 0..crate::limits::TERMINAL_VIEWERS_MOST {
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
    actor.ending.cancellation.cancel();
    actor.run().await;
}

#[tokio::test]
async fn revoked_pending_input_is_discarded_before_a_real_pty_write() {
    let (session, mut actor, _root) = real_terminal(None).await;
    let authorization = CancellationToken::new();
    actor
        .typing
        .add(
            Bytes::from_static(b"REVOKED\n"),
            Some(authorization.clone()),
        )
        .expect("queued input");
    authorization.cancel();
    assert!(actor.typing.next(&actor.pty, false).is_none());
    assert!(actor.typing.is_empty());
    assert_eq!(session.input_budget.available_permits(), MOST_WAITING_INPUT);
    actor
        .typing
        .add(Bytes::from_static(b"ALLOWED\n"), None)
        .expect("allowed input");
    let mut captured = Vec::new();
    let mut buffer = [0_u8; 4096];
    tokio::time::timeout(Duration::from_secs(2), async {
        while !captured.windows(7).any(|slice| slice == b"ALLOWED") {
            let in_flight = actor.reader.write_in_flight();
            let input = actor.typing.next(&actor.pty, in_flight);
            match actor
                .reader
                .transfer(&mut buffer, input.as_deref())
                .await
                .expect("pty transfer")
            {
                Transfer::Wrote(count) => actor.typing.wrote(count),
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
    actor.ending.cancellation.cancel();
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
            .filter(|change| {
                matches!(
                    change,
                    SessionChange::Here {
                        said: Said::Seen,
                        ..
                    }
                )
            })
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
    let not_the_owner = text!("Only the other devices of this computer's owner watch its screen.");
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
        .send(HostRequest::Pipe {
            connection_id: friend_view,
            key: crate::pipe::SCREEN_PIPE.to_owned(),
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
            crate::pipe::SCREEN_PIPE,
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

async fn status(session: &TerminalSession) -> ProgramStatus {
    let mut record = session.record.subscribe();
    let told = record.wait_for(|record| record.status.is_some());
    tokio::time::timeout(Duration::from_secs(5), told)
        .await
        .expect("program status")
        .expect("open terminal")
        .status
        .clone()
        .expect("status")
}

#[tokio::test]
async fn meeting_notes_cannot_answer_a_question_or_go_to_a_different_agent() {
    use crate::agents::Agent;
    let (session, _changes, _root) =
        shell("printf '\\033]7501;state=blocked:kind=permission:app=codex\\007'; exec /bin/cat")
            .await;
    status(&session).await;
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
async fn a_message_does_not_answer_a_question_that_only_the_screen_shows() {
    let questions = [
        ("codex", "  Implement this plan?"),
        ("copilot", "│ Do you trust the files in this folder?   │"),
    ];
    for (agent, question) in questions {
        let (session, _changes, _root) = shell(&format!(
            "printf '{question}\\r\\n\\033]7501;state=idle:app={agent}\\007'; exec /bin/cat"
        ))
        .await;
        status(&session).await;
        let answer = session.message("Hello".to_owned(), Uuid::now_v7()).await;
        assert!(matches!(answer, Err(Error::Text(_))), "{agent}: {answer:?}");
        let mut record = session.record.subscribe();
        let waits = record.wait_for(|record| {
            let status = record.status.as_ref();
            status.is_some_and(|status| status.state == ProgramState::Blocked)
        });
        let waits = tokio::time::timeout(Duration::from_secs(5), waits).await;
        assert!(waits.is_ok_and(|waits| waits.is_ok()), "{agent} rests");
        session.close().await.expect("close");
    }
}

#[tokio::test]
async fn a_delayed_agent_can_tell_the_end_of_a_message_from_enter() {
    let (session, _changes, _root) = shell(
        "stty raw -echo; printf '\\033[?2004h\\033]7501;state=idle:app=codex\\007'; exec /bin/cat",
    )
    .await;
    status(&session).await;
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
        .message("[Kodosi] Local".to_owned(), delivery)
        .await
        .expect("message");
    assert!(matches!(
        session.message("\r".to_owned(), Uuid::now_v7()).await,
        Err(Error::EnterHeld)
    ));
    session
        .message("\r".to_owned(), delivery)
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
    let (session, _changes, _root) =
        shell("printf '\\033]7501;state=idle:app=claude-code\\007'; exec /bin/cat").await;
    let mut viewer = session.subscribe().await.expect("subscribe");
    let resume = session.await_resume().expect("arm continuation");
    status(&session).await;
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

async fn at_prompt(session: &TerminalSession, expected: bool) {
    let mut prompt = session.prompt.clone();
    let told = prompt.wait_for(|prompt| *prompt == expected);
    tokio::time::timeout(Duration::from_secs(5), told)
        .await
        .expect("prompt change")
        .expect("open terminal");
}

#[tokio::test]
async fn a_command_runs_only_while_the_shell_is_at_its_prompt() {
    let root = tempfile::tempdir().expect("temp cwd");
    let (new, _changes) = NewSession::of("/bin/sh", &["-i"], root.path());
    let session = TerminalSession::spawn(new)
        .await
        .expect("interactive shell");
    at_prompt(&session, true).await;

    let subscription = session.subscribe().await.expect("subscribe");
    session
        .input(
            subscription.connection_id,
            Bytes::from_static(b": half typed "),
        )
        .expect("input");
    session
        .run(
            "printf '\\033]7501;state=done:msg=UmFu\\007'".to_owned(),
            None,
        )
        .await
        .expect("run at the prompt");
    assert_eq!(status(&session).await.message, Some("Ran".to_owned()));

    session
        .run("sleep 30".to_owned(), None)
        .await
        .expect("start a program");
    at_prompt(&session, false).await;
    assert!(session.run("printf no".to_owned(), None).await.is_err());
    session.close().await.expect("close");
    drop(session);
}

#[tokio::test]
async fn the_end_of_an_agent_restores_its_own_quiet_settings_and_not_those_of_the_next_one() {
    let root = tempfile::tempdir().expect("temp cwd");
    let settings = root.path().join("settings.json");
    std::fs::write(&settings, r#"{"banner":"always"}"#).expect("settings");
    let is_quiet = || {
        !std::fs::read_to_string(&settings)
            .unwrap()
            .contains("always")
    };
    let (folder, shell) = (root.path(), Path::new("/bin/sh"));
    let launcher = crate::agents::Launcher::load(folder, folder, shell, false);
    let (new, _changes) = NewSession::of(shell, &["-i"], folder);
    let session = TerminalSession::spawn(new).await.expect("shell");
    at_prompt(&session, true).await;

    for (name, encoded) in [("one", "b25l"), ("two", "dHdv")] {
        let status = format!("state=working:app=copilot-cli:msg={encoded}");
        let agent = format!("sh -c 'printf \"\\033]7501;{status}\\007\"; read -r end'");
        // The next one starts at once, before the terminal saw the end of the last one.
        loop {
            let settings = Some(settings.clone());
            let launch = launcher.own_line(&agent, None, settings).await;
            if session.run(launch.line, launch.quiet).await.is_ok() {
                break;
            }
        }
        let mut record = session.record.subscribe();
        let runs = record.wait_for(|record| {
            let status = record.status.as_ref();
            record.program.as_deref() == Some("copilot")
                && status.is_some_and(|status| status.message.as_deref() == Some(name))
        });
        let runs = tokio::time::timeout(Duration::from_secs(5), runs).await;
        assert!(runs.is_ok_and(|runs| runs.is_ok()), "{name} does not run");
        assert!(is_quiet(), "{name} lost its settings");
        session
            .send_input(Bytes::from_static(b"\n"))
            .await
            .expect("the end of the agent");
    }
    let restored = async {
        while is_quiet() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let restored = tokio::time::timeout(Duration::from_secs(5), restored).await;
    assert!(restored.is_ok(), "the settings stay quiet");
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
        .write_input(
            subscription.connection_id,
            Bytes::from_static(b"start\n"),
            false,
        )
        .await
        .unwrap();
    wait_text(&mut subscription, b"READY").await;
    let first = Bytes::from(vec![b'x'; 65_536]);
    drop(session.write_input(subscription.connection_id, first.clone(), false));
    session
        .write_input(
            subscription.connection_id,
            Bytes::from_static(b"tail"),
            false,
        )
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
async fn a_smaller_screen_keeps_the_lines_above_a_saved_cursor_here_and_on_other_devices() {
    let terminal = |size| {
        SessionTerminalHandle::spawn(size, Vec::new(), TerminalLook::Dark).expect("terminal")
    };
    let (large, small) = (
        TerminalSize::new(26, 49).expect("size"),
        TerminalSize::new(13, 43).expect("size"),
    );
    let (output, mut published) = broadcast::channel(16);
    let mut screen = Screen::new(
        Uuid::now_v7(),
        terminal(large),
        (large, CellPixels::default()),
        output,
    );
    let lines = (1..=10).map(|n| format!("line {n}")).collect::<Vec<_>>();
    // A full-screen program saves the cursor on the last row, then the screen is cleared.
    let shown = format!(
        "{}\x1b[?1049h\x1b[?1049l\x1b[H\x1b[2J{}\r\n\x1b]133;A\x07$ \x1b]133;B\x07",
        "\r\n".repeat(25),
        lines.join("\r\n"),
    );
    screen.show(Bytes::from(shown)).await.expect("output");

    screen
        .resize(small, CellPixels::default())
        .await
        .expect("resize");

    let elsewhere = terminal(large);
    while let Ok(frame) = published.try_recv() {
        elsewhere
            .ask(move |terminal| match frame {
                PublishedFrame::Raw { bytes, .. } => terminal.process_output(&bytes).map(drop),
                PublishedFrame::Resize(to) => {
                    let size = TerminalSize::new(to.rows, to.cols).expect("size");
                    terminal.resize(size, to.cell).map(drop)
                }
                _ => panic!("unexpected publication frame"),
            })
            .await
            .expect("the view follows");
    }
    let here = screen.ask(|terminal| terminal.text(false)).await;
    let there = elsewhere.ask(|terminal| terminal.text(false)).await;
    for text in [here, there] {
        let text = text.expect("text");
        assert!(text.starts_with(&lines.join("\n")), "{text:?}");
    }
}
