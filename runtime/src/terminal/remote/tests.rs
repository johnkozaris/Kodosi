use std::time::Duration;

use super::{task::reconnecting, *};
use crate::{
    network::{
        RECONNECT_WAIT, RemoteSession, RemoteUpdate, TerminalEnd, TestRemoteRequest,
        test_remote_connection,
    },
    terminal::{CellPixels, Checkpoint, ControlFrame, Resize, Told},
    text::Text,
};

fn session() -> RemoteSession {
    RemoteSession {
        id: Uuid::now_v7(),
        incarnation_id: Uuid::from_u128(7),
        name: "remote".to_owned(),
        owner_user_id: "owner".to_owned(),
        owner_name: "Owner".to_owned(),
        host_device_id: "host".to_owned(),
        host_name: "Host".to_owned(),
        project_id: None,
        project_name: None,
        shared_with: vec![],
        online: true,
        status: None,
        hidden: false,
        restored_from: None,
        marked_unread: false,
        dosi: false,
    }
}

const CELL: CellPixels = CellPixels {
    width: 8,
    height: 16,
};

fn checkpoint(rows: u16, cols: u16, bytes: &[u8]) -> Checkpoint {
    let mut terminal = ghostty_vt::Terminal::new(cols, rows, ghostty_vt::TerminalPolicy::default())
        .expect("real terminal");
    terminal
        .resize(cols, rows, CELL.width, CELL.height)
        .expect("host cells");
    terminal.write(bytes).expect("terminal output");
    let snapshot = terminal
        .snapshot(crate::terminal::snapshot_limits(u64::MAX))
        .expect("snapshot");
    Checkpoint::new(snapshot, false).expect("checkpoint")
}

async fn next_request(requests: &mut mpsc::Receiver<TestRemoteRequest>) -> TestRemoteRequest {
    tokio::time::timeout(Duration::from_secs(2), requests.recv())
        .await
        .expect("request timeout")
        .expect("request")
}

async fn start() -> (
    RemoteTerminal,
    Subscription,
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
    mpsc::Receiver<SessionChange>,
) {
    start_typing_on(&Arc::default()).await
}

async fn start_typing_on(
    typing: &Arc<TypingLine>,
) -> (
    RemoteTerminal,
    Subscription,
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
    mpsc::Receiver<SessionChange>,
) {
    let (mut connection, mut requests, updates) = test_remote_connection(session());
    connection.typing = Arc::clone(typing);
    let (changes, receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    let subscription = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"initial"),
            next_sequence: 0,
        })
        .await
        .expect("initial cut");
    (
        terminal,
        subscription.await.expect("subscription"),
        requests,
        updates,
        receiver,
    )
}

async fn drain_updates(
    updates: &mpsc::Sender<RemoteUpdate>,
    changes: &mut mpsc::Receiver<SessionChange>,
) {
    updates
        .send(RemoteUpdate::Metadata(
            crate::terminal::TerminalMetadata::default(),
        ))
        .await
        .expect("barrier");
    let change = tokio::time::timeout(Duration::from_secs(2), changes.recv())
        .await
        .expect("barrier timeout")
        .expect("barrier change");
    assert!(matches!(
        change,
        SessionChange::There {
            told: Told::Metadata(_),
            ..
        }
    ));
}

#[tokio::test]
async fn resize_after_initial_checkpoint_forces_fresh_capture() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, mut receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"first"),
            next_sequence: 0,
        })
        .await
        .expect("initial checkpoint");
    updates
        .send(RemoteUpdate::Resize(Resize {
            rows: 8,
            cols: 40,
            cell: CellPixels {
                width: 9,
                height: 18,
            },
            at_sequence: 0,
        }))
        .await
        .expect("resize invalidating cached checkpoint");
    drain_updates(&updates, &mut receiver).await;
    let pending = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(8, 40, b"resized"),
            next_sequence: 0,
        })
        .await
        .expect("fresh resized checkpoint");
    let subscription = pending.await.expect("subscription");
    assert_eq!(subscription.checkpoint.rows(), 8);
    assert_eq!(subscription.checkpoint.cols(), 40);
    terminal.disconnect();
}

#[tokio::test]
async fn a_remote_close_carries_the_hosts_final_sequence_even_when_output_is_missing() {
    let (_terminal, mut view, _requests, updates, _changes) = start().await;
    updates
        .send(RemoteUpdate::Ended(TerminalEnd {
            final_sequence: 3,
            reason: Text::plain("Exited."),
        }))
        .await
        .expect("host end");
    let Some(crate::terminal::Frame::Control(ControlFrame::Closed {
        reason,
        final_sequence,
    })) = view.recv().await.expect("close")
    else {
        panic!("missing close")
    };
    assert_eq!(final_sequence, 3);
    assert_eq!(reason.to_string(), "Exited. Some output is missing.");
}

#[tokio::test]
async fn raw_before_a_checkpoint_does_not_connect() {
    let (connection, mut requests, updates) = test_remote_connection(session());
    let (changes, _receiver) = mpsc::channel(16);
    let terminal = RemoteTerminal::spawn(connection, changes);
    let pending = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"old continuation"),
        })
        .await
        .expect("continuation");
    assert!(pending.await.is_err());
    assert!(terminal.is_closed());
    drop(terminal);
}

#[tokio::test]
async fn resync_gives_an_open_view_a_new_snapshot_without_closing_it() {
    let (terminal, mut view, _requests, updates, _changes) = start().await;
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"before"),
        })
        .await
        .expect("output");
    updates.send(RemoteUpdate::Resync).await.expect("resync");
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 40,
        })
        .await
        .expect("new cut");
    updates
        .send(RemoteUpdate::Raw {
            sequence: 40,
            bytes: Bytes::from_static(b"after"),
        })
        .await
        .expect("continuation");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 40,
            ..
        })
    ));
    assert_eq!(view.data.recv().await.expect("old output").sequence, 0);
    assert_eq!(view.data.recv().await.expect("new output").sequence, 40);
    assert!(!terminal.is_closed());
    terminal.disconnect();
}

async fn interrupted(changes: &mut mpsc::Receiver<SessionChange>, terminal: &RemoteTerminal) {
    let change = tokio::time::timeout(Duration::from_secs(1), changes.recv())
        .await
        .expect("interruption timeout")
        .expect("interruption");
    assert!(
        matches!(change, SessionChange::There { instance, told: Told::Interrupted(_), .. } if instance == terminal.instance_id)
    );
    assert!(!terminal.is_closed());
}

async fn reconnect(
    terminal: &RemoteTerminal,
    typing: &Arc<TypingLine>,
) -> (
    mpsc::Receiver<TestRemoteRequest>,
    mpsc::Sender<RemoteUpdate>,
) {
    let (mut connection, requests, updates) = test_remote_connection(session());
    connection.typing = Arc::clone(typing);
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 70,
        })
        .await
        .expect("new cut");
    (requests, updates)
}

#[tokio::test(start_paused = true)]
async fn a_remote_paste_cannot_complete_after_a_lost_upload() {
    let (terminal, _view, mut requests, updates, mut changes) = start().await;
    let file = |name: &str| SentFile::new(Bytes::from_static(b"example"), name.to_owned()).unwrap();
    let pending = tokio::spawn(terminal.send_file(file("one.txt"), FileUse::Paste));
    let TestRemoteRequest::File {
        file: first,
        reply: _pending,
        ..
    } = next_request(&mut requests).await
    else {
        panic!("expected the first file")
    };
    assert_eq!(first.name, "one.txt");
    drop(updates);
    while !matches!(
        changes.recv().await.unwrap(),
        SessionChange::There {
            told: Told::Interrupted(_),
            ..
        }
    ) {}
    assert!(pending.await.unwrap().is_err());
    tokio::time::advance(RECONNECT_WAIT + Duration::from_secs(1)).await;

    let (mut requests, _updates) = reconnect(&terminal, &Arc::default()).await;
    let fresh = tokio::spawn(terminal.send_file(file("fresh.txt"), FileUse::Paste));
    loop {
        match next_request(&mut requests).await {
            TestRemoteRequest::File { file, reply, .. } => {
                assert_eq!(file.name, "fresh.txt");
                reply.send(Ok(Some(file.name))).unwrap();
                break;
            }
            TestRemoteRequest::Checkpoint => {}
            _ => panic!("unexpected request"),
        }
    }
    assert_eq!(fresh.await.unwrap().unwrap(), "fresh.txt");
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn an_attachment_waiting_for_reconnection_expires_even_without_other_input() {
    let (terminal, _view, _requests, updates, mut changes) = start().await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let file = SentFile::new(Bytes::from_static(b"example"), "readme.txt".into()).unwrap();
    let waiting = terminal.send_file(file.clone(), FileUse::Canvas);
    let failed = tokio::time::timeout(RECONNECT_WAIT + Duration::from_secs(1), waiting)
        .await
        .expect("the attachment must finish")
        .unwrap_err();
    assert_eq!(failed.to_string(), reconnecting().to_string());
    assert!(terminal.send_file(file, FileUse::Paste).await.is_err());
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn losing_the_start_before_the_mailbox_also_stops_the_rest_of_a_command() {
    let typing = Arc::default();
    let (terminal, view, _requests, _updates, _changes) = start_typing_on(&typing).await;
    let type_keys =
        |keys| terminal.write_input(view.connection_id, Bytes::from_static(keys), false);
    let room = Arc::clone(&terminal.input_budget)
        .try_acquire_many_owned(u32::try_from(MOST_WAITING_INPUT).unwrap())
        .unwrap();
    assert!(type_keys(b"echo ").await.is_err());
    drop(room);
    assert!(type_keys(b"hello\r").await.is_err());
    assert!(!typing.is_unconfirmed());
    tokio::time::advance(Duration::from_secs(1)).await;
    type_keys(b"fresh").await.unwrap();
    assert_eq!(typing.waits(), b"fresh");
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn work_that_waits_too_long_for_the_link_is_refused_and_never_sent() {
    let typing = Arc::default();
    let (terminal, view, _requests, updates, mut changes) = start_typing_on(&typing).await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let typed = tokio::spawn(terminal.write_input(
        view.connection_id,
        Bytes::from_static(b"too late"),
        false,
    ));
    let asked = tokio::spawn(terminal.ask(crate::canvas::CanvasRequest::Remove { keys: vec![] }));
    let refused = |result: Result<()>| result.expect_err("refused").to_string();
    let reconnecting = reconnecting().to_string();
    assert_eq!(refused(typed.await.expect("task")), reconnecting);
    assert_eq!(
        asked.await.expect("task").expect_err("refused").to_string(),
        reconnecting
    );
    assert_eq!(
        refused(
            terminal
                .write_input(view.connection_id, Bytes::from_static(b"still away"), false)
                .await
        ),
        reconnecting
    );
    let (_requests, _updates) = reconnect(&terminal, &typing).await;
    let typed = |words| terminal.write_input(view.connection_id, Bytes::from_static(words), false);
    let rest = typed(b" and on").await;
    assert!(rest.is_err(), "it belongs to what was refused");
    tokio::time::sleep(Duration::from_secs(1)).await;
    typed(b"fresh").await.expect("a new line");
    assert_eq!(typing.waits(), b"fresh");
    terminal.disconnect();
}

#[tokio::test(start_paused = true)]
async fn what_is_typed_before_and_after_a_loss_is_noticed_goes_in_as_a_whole_or_not_at_all() {
    for (back, goes_in) in [(1, &b"cd /tmp/scratch && rm -rf *\r"[..]), (5, b"")] {
        let typing = Arc::default();
        let (terminal, view, _requests, updates, mut changes) = start_typing_on(&typing).await;
        let typed =
            |words| terminal.write_input(view.connection_id, Bytes::from_static(words), false);
        typed(b"cd /tmp/scratch && ").await.expect("typed");
        tokio::time::advance(Duration::from_secs(8)).await;
        drop(updates);
        interrupted(&mut changes, &terminal).await;
        let end = tokio::spawn(typed(b"rm -rf *\r"));
        tokio::time::sleep(Duration::from_secs(back)).await;
        typing.connects(0);
        let (_requests, _updates) = reconnect(&terminal, &typing).await;
        assert_eq!(end.await.expect("task").is_ok(), !goes_in.is_empty());
        assert_eq!(typing.waits(), goes_in);
        terminal.disconnect();
    }
}

#[tokio::test(start_paused = true)]
async fn typing_ends_by_the_age_of_the_first_words_however_late_the_loss_is_noticed() {
    let (terminal, view, mut requests, updates, mut changes) = start().await;
    let _asked = terminal.end(false);
    let _unanswered = next_request(&mut requests).await;
    let words = Bytes::from_static(b"ls\r");
    let typed = tokio::spawn(terminal.write_input(view.connection_id, words, false));
    tokio::time::sleep(Duration::from_secs(9)).await;
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let typed = tokio::time::timeout(Duration::from_secs(2), typed).await;
    assert!(matches!(
        typed.expect("in time").expect("task"),
        Err(Error::Input {
            unconfirmed: false,
            ..
        })
    ));
    terminal.disconnect();
}

#[tokio::test]
async fn a_new_connection_gives_an_open_view_a_snapshot_in_place() {
    let (terminal, mut view, _requests, updates, mut changes) = start().await;
    updates
        .send(RemoteUpdate::Raw {
            sequence: 0,
            bytes: Bytes::from_static(b"before"),
        })
        .await
        .expect("output");
    drop(updates);
    interrupted(&mut changes, &terminal).await;
    let (connection, _requests, updates) = test_remote_connection(session());
    let typing = Arc::clone(&connection.typing);
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the gap"),
            next_sequence: 70,
        })
        .await
        .expect("new cut");
    updates
        .send(RemoteUpdate::Raw {
            sequence: 70,
            bytes: Bytes::from_static(b"after"),
        })
        .await
        .expect("continuation");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 70,
            ..
        })
    ));
    assert_eq!(view.data.recv().await.expect("old output").sequence, 0);
    assert_eq!(view.data.recv().await.expect("new output").sequence, 70);
    terminal
        .write_input(view.connection_id, Bytes::from_static(b"after"), false)
        .await
        .expect("typed");
    assert_eq!(typing.waits(), b"after");
    terminal.disconnect();
}

#[tokio::test]
async fn what_is_typed_goes_on_one_line_in_order_and_after_what_was_asked_before() {
    let typing = Arc::default();
    let (terminal, view, mut requests, _updates, _changes) = start_typing_on(&typing).await;
    let typed = |bytes| terminal.write_input(view.connection_id, Bytes::from_static(bytes), false);
    typed(b"a").await.expect("typed");
    assert_eq!(typing.waits(), b"a");
    let _asked = terminal.end(false);
    let TestRemoteRequest::Control { reply, .. } = next_request(&mut requests).await else {
        panic!("the interruption goes to the other computer");
    };
    let (second, third) = (typed(b"b"), typed(b"c"));
    // Both are in the queue of the terminal now. A later request says that it has seen them.
    let cut = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    drop(cut);
    assert_eq!(typing.waits(), b"a", "they wait for the interruption");
    reply.send(Ok(Value::Null)).expect("answer");
    second.await.expect("typed");
    third.await.expect("typed");
    assert_eq!(typing.waits(), b"abc");
    terminal.disconnect();
}

#[tokio::test]
async fn a_late_view_receives_fresh_checkpoint_and_contiguous_suffix_without_resetting_the_old_view()
 {
    let (terminal, mut original, mut requests, updates, _changes) = start().await;
    let late = terminal.subscribe();
    assert!(matches!(
        next_request(&mut requests).await,
        TestRemoteRequest::Checkpoint
    ));
    for sequence in 0..3 {
        updates
            .send(RemoteUpdate::Raw {
                sequence,
                bytes: Bytes::from_static(b"x"),
            })
            .await
            .expect("raw");
        assert_eq!(
            original
                .data
                .recv()
                .await
                .expect("original continues")
                .sequence,
            sequence
        );
    }
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"x"),
            next_sequence: 1,
        })
        .await
        .expect("fresh but lagging capture");
    let mut late = late.await.expect("late subscriber");
    assert_eq!(late.next_sequence, 1);
    assert_eq!(late.data.recv().await.expect("replay1").sequence, 1);
    assert_eq!(late.data.recv().await.expect("replay2").sequence, 2);
    assert!(original.control.try_recv().is_err());
    updates
        .send(RemoteUpdate::Raw {
            sequence: 3,
            bytes: Bytes::from_static(b"y"),
        })
        .await
        .expect("raw");
    assert_eq!(
        original.data.recv().await.expect("original live").sequence,
        3
    );
    assert_eq!(late.data.recv().await.expect("late live").sequence, 3);
    terminal.disconnect();
}

#[tokio::test]
async fn a_control_without_a_known_result_makes_the_terminal_connect_again_and_is_not_repeated() {
    let typing = Arc::default();
    let (terminal, view, mut requests, _updates, mut changes) = start_typing_on(&typing).await;
    terminal
        .write_input(view.connection_id, Bytes::from_static(b"kept"), false)
        .await
        .expect("typed");
    let _focused = terminal.focus(view.connection_id, true, false);
    let TestRemoteRequest::Control { reply, .. } = next_request(&mut requests).await else {
        panic!("the focus goes to the other computer");
    };
    reply
        .send(Err(crate::network::Error::Closed))
        .expect("unknown result");
    interrupted(&mut changes, &terminal).await;
    assert!(requests.try_recv().is_err());
    assert_eq!(typing.waits(), b"kept", "the next connection carries it on");
    terminal.disconnect();
}

#[tokio::test]
async fn disconnect_does_not_wait_behind_an_in_flight_control_or_full_queue() {
    let (terminal, subscriber, mut requests, _updates, mut changes) = start().await;
    let typed =
        |bytes| terminal.write_input(subscriber.connection_id, Bytes::from_static(bytes), false);
    let _pending = terminal.end(false);
    let _unconfirmed = next_request(&mut requests).await;
    let _queued = (0..256).map(|_| typed(b"queued")).collect::<Vec<_>>();
    terminal.disconnect();
    assert!(terminal.is_closed());
    assert!(
        tokio::time::timeout(Duration::from_secs(1), changes.recv())
            .await
            .expect("timely closure")
            .is_some()
    );
}

#[tokio::test]
async fn a_hidden_terminal_pauses_keeps_its_view_and_sends_what_was_typed_when_it_resumes() {
    let typing = Arc::default();
    let (terminal, mut view, _requests, _updates, mut changes) = start_typing_on(&typing).await;
    terminal.show(false);
    let change = tokio::time::timeout(Duration::from_secs(1), changes.recv())
        .await
        .expect("pause timeout")
        .expect("pause");
    assert!(
        matches!(change, SessionChange::There { instance, told: Told::Paused, .. } if instance == terminal.instance_id)
    );
    assert!(!terminal.is_closed());
    assert!(view.control.try_recv().is_err());
    terminal.show(true);
    let typed = terminal.write_input(
        view.connection_id,
        Bytes::from_static(b"typed while it resumes"),
        false,
    );
    let (mut connection, _requests, updates) = test_remote_connection(session());
    connection.typing = Arc::clone(&typing);
    assert!(terminal.resume(connection));
    updates
        .send(RemoteUpdate::Checkpoint {
            checkpoint: checkpoint(4, 20, b"after the pause"),
            next_sequence: 9,
        })
        .await
        .expect("new cut");
    assert!(matches!(
        view.control.recv().await,
        Some(ControlFrame::Snapshot {
            next_sequence: 9,
            ..
        })
    ));
    typed.await.expect("typed");
    assert_eq!(typing.waits(), b"typed while it resumes");
    terminal.disconnect();
}
