use super::*;

#[tokio::test]
async fn reconnect_preserves_unconfirmed_typing_until_new_input_is_acknowledged() {
    use crate::network::{RemoteLoss, RemoteUpdate, TestRemoteRequest};

    let (mut runtime, _root) = registry_fixture();
    let (tx, mut changes) = mpsc::channel(16);
    runtime.changes = tx;
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (view, _old, updates) = open_view(&mut runtime, &remote).await;
    updates
        .send(RemoteUpdate::Closed(RemoteLoss {
            reason: crate::text::Text::plain("connection ended"),
            input_unconfirmed: true,
        }))
        .await
        .unwrap();
    // The transport can be replaced while its interruption is still in the actor mailbox.
    let loss = changes.recv().await.unwrap();
    let consumer = Uuid::now_v7();
    let lifetime = CancellationToken::new();
    let open = open_remote(remote.id);
    runtime.command(
        &as_client(&runtime, open.clone()),
        consumer,
        lifetime.clone(),
        Origin::App,
    );
    let (connection, mut requests, updates) =
        crate::network::test_remote_connection(remote.clone());
    connected(&mut runtime, remote.id, Ok(connection));
    runtime.change(loss);
    let notice = runtime.entries()[0].message.clone().unwrap();
    assert!(notice.to_string().contains("unconfirmed"));
    show(&mut runtime, consumer, &lifetime, &[remote.id]);
    assert!(runtime.answers.contains_key(open.request_id()));
    runtime.change(changes.recv().await.unwrap());
    assert!(!runtime.answers.contains_key(open.request_id()));
    assert!(runtime.reconnect_due().is_none());
    assert_eq!(remote_state(&runtime, remote.id).1, SessionStatus::Running);
    updates.send(first_snapshot()).await.unwrap();
    assert_eq!(runtime.entries()[0].message.as_ref(), Some(&notice));
    let (reply, result) = oneshot::channel();
    runtime.input(
        remote.id,
        remote.incarnation_id,
        view.connection_id,
        Bytes::from_static(b"x"),
        Arc::new(tokio::sync::Semaphore::new(1))
            .acquire_owned()
            .await
            .unwrap(),
        Some(reply),
    );
    loop {
        match requests.recv().await.unwrap() {
            TestRemoteRequest::Checkpoint => {}
            TestRemoteRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
            } => {
                assert_eq!(bytes, b"x");
                reply.send(Ok(Value::Null)).unwrap();
            }
            TestRemoteRequest::Delivered { reply } => {
                assert_eq!(runtime.entries()[0].message.as_ref(), Some(&notice));
                reply.send(()).unwrap();
                break;
            }
            _ => panic!("unexpected request"),
        }
    }
    while runtime.inputs.waits(&remote.id) {
        complete_next_job(&mut runtime).await;
    }
    result.await.unwrap().unwrap();
    assert!(runtime.entries()[0].message.is_none());
}

#[tokio::test]
async fn a_late_explicit_open_cannot_restore_an_old_terminal() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let old = remote_session(id, Uuid::now_v7());
    let replacement = remote_session(id, Uuid::now_v7());
    runtime.replace_remotes(vec![old.clone()]);
    let command = open_remote(id);
    runtime.command(
        &as_client(&runtime, command.clone()),
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::App,
    );
    let (attempt, _) = runtime.views[&id].attempt().unwrap();
    runtime.replace_remotes(vec![replacement.clone()]);
    let (late, _requests, _updates) = crate::network::test_remote_connection(old);
    runtime.connected(id, attempt, Ok(late));
    assert_eq!(
        runtime.remotes[&id].listed.incarnation_id,
        replacement.incarnation_id
    );
    assert!(runtime.remote(id).is_none());
    assert!(!runtime.answers.contains_key(command.request_id()));
}

#[tokio::test]
async fn only_the_owners_devices_offer_the_screen_and_only_of_a_computer_that_can_share_it() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let desktop = my_terminal("studio");
    let server = my_terminal("server");
    let friends = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let terminals = vec![desktop.clone(), server.clone(), friends.clone()];
    runtime.replace_remotes(terminals.clone());
    let _links = [(&desktop, true), (&server, false), (&friends, true)].map(
        |(terminal, screen_available)| {
            let (connection, requests, updates) =
                crate::network::test_remote_connection(terminal.clone());
            install_remote(&mut runtime, connection);
            let instance = runtime.remote(terminal.id).unwrap().instance_id;
            let metadata = crate::terminal::TerminalMetadata {
                screen_available,
                ..Default::default()
            };
            runtime.change(SessionChange::There {
                id: terminal.id,
                instance,
                told: Told::Metadata(metadata),
            });
            (requests, updates)
        },
    );
    runtime.replace_remotes(terminals);
    runtime.jobs.shutdown().await;
    assert!(runtime.entry(desktop.id).unwrap().shows_screen);
    assert!(
        !runtime.entry(server.id).unwrap().shows_screen,
        "a computer that cannot share its screen, such as a server without a desktop"
    );
    assert!(
        !runtime.entry(friends.id).unwrap().shows_screen,
        "the computer of a friend"
    );
}
