use std::collections::BTreeSet;

use super::*;

#[tokio::test]
async fn closed_remote_is_not_reported_connected_and_old_close_cannot_replace_new_connection() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    let remote = remote_session(id, incarnation);
    let (old, _requests, _updates) = crate::network::test_remote_connection(remote.clone());
    install_remote(&mut runtime, old);
    let old_instance = runtime.remote(id).unwrap().instance_id;
    runtime.remote(id).unwrap().disconnect();
    runtime.replace_remotes(vec![remote.clone()]);
    assert_eq!(
        runtime.remotes[&id].connection_state,
        ConnectionState::Offline
    );
    assert!(runtime.remote(id).is_none());
    let (new, _requests, _updates) = crate::network::test_remote_connection(remote);
    install_remote(&mut runtime, new);
    let new_instance = runtime.remote(id).unwrap().instance_id;
    runtime.change(SessionChange::RemoteClosed {
        id,
        incarnation,
        instance_id: old_instance,
        loss: crate::text::Text::plain("old connection").into(),
    });
    assert_eq!(runtime.remote(id).unwrap().instance_id, new_instance);
    runtime.remote(id).unwrap().disconnect();
}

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
    assert!(runtime.answers().contains_key(open.request_id()));
    runtime.change(changes.recv().await.unwrap());
    assert!(!runtime.answers().contains_key(open.request_id()));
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
async fn remote_demand_is_released_only_by_its_consumer() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    runtime.replace_remotes(vec![remote_session(id, Uuid::now_v7())]);
    let desktop = Uuid::now_v7();
    let cli = Uuid::now_v7();
    let cli_lifetime = CancellationToken::new();
    for (consumer, lifetime) in [
        (desktop, CancellationToken::new()),
        (cli, cli_lifetime.clone()),
    ] {
        runtime
            .apply_for_consumer(
                &Command::OpenRemote {
                    request_id: Uuid::now_v7().to_string(),
                    session_id: id.to_string(),
                },
                consumer,
                lifetime,
            )
            .unwrap();
    }
    runtime
        .apply_for_consumer(
            &Command::DisconnectRemote {
                session_id: id.to_string(),
                request_id: Uuid::now_v7().to_string(),
            },
            desktop,
            CancellationToken::new(),
        )
        .unwrap();
    assert!(runtime.views[&id].attempt().is_some());
    cli_lifetime.cancel();
    runtime.prune_views();
    assert!(!runtime.views.contains_key(&id));
}

#[tokio::test]
async fn sessions_hosted_by_an_earlier_run_are_ended_instead_of_listed() {
    let (mut runtime, _root) = registry_fixture();
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled: true,
    });
    let mut orphan = remote_session(Uuid::now_v7(), Uuid::now_v7());
    orphan.host_device_id = "this-device".to_owned();
    orphan.owner_user_id = "owner".to_owned();
    let other = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![orphan.clone(), other.clone()]);
    assert!(!runtime.remotes.contains_key(&orphan.id));
    assert!(runtime.remotes.contains_key(&other.id));
    assert!(runtime.publications.unpublishing.contains(&orphan.id));
    assert!(!runtime.publications.unpublishing.contains(&other.id));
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
    runtime.complete(Job {
        scope: runtime.scope.clone(),
        completion: Completion::Connected {
            id,
            attempt,
            result: Ok(late),
        },
    });
    assert_eq!(
        runtime.remotes[&id].incarnation_id,
        replacement.incarnation_id.to_string()
    );
    assert!(runtime.remote(id).is_none());
    assert!(!runtime.answers().contains_key(command.request_id()));
}

#[tokio::test(start_paused = true)]
async fn unviewed_commands_share_one_connection_until_the_last_answer() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let remote = remote_session(id, Uuid::now_v7());
    runtime.replace_remotes(vec![remote.clone()]);
    let command = || Command::ShowChanges {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
        expected_runtime_incarnation_id: remote.incarnation_id.to_string(),
    };
    runtime.apply(&command()).unwrap();
    runtime.apply(&command()).unwrap();
    runtime.jobs.shutdown().await;
    let (link, mut requests, updates) = crate::network::test_remote_connection(remote.clone());
    connected(&mut runtime, id, Ok(link));
    updates.send(first_snapshot()).await.unwrap();
    for left in [true, false] {
        let Some(crate::network::TestRemoteRequest::Control {
            control: TerminalControl::Changes,
            reply,
        }) = timeout(Duration::from_secs(5), requests.recv())
            .await
            .unwrap()
        else {
            panic!("missing changes request")
        };
        reply.send(Ok(Value::Null)).unwrap();
        complete_next_job(&mut runtime).await;
        runtime.prune_views();
        assert_eq!(runtime.remote(id).is_some(), left);
    }
}

#[tokio::test]
async fn catalog_replacement_cancels_inflight_automatic_recovery() {
    let (mut runtime, _root) = registry_fixture();
    let id = Uuid::now_v7();
    let incarnation = Uuid::now_v7();
    runtime.replace_remotes(vec![remote_session(id, incarnation)]);
    runtime
        .apply_for_consumer(&open_remote(id), Uuid::now_v7(), CancellationToken::new())
        .unwrap();
    connected(&mut runtime, id, Err(Error::Busy));
    runtime.retry_views_now();
    runtime.reconnect_views();
    let (_, cancellation) = runtime.views[&id].attempt().unwrap();
    runtime.replace_remotes(vec![remote_session(id, Uuid::now_v7())]);
    assert!(cancellation.is_cancelled());
    assert!(!runtime.views.contains_key(&id));
}

#[tokio::test]
async fn a_blocked_terminal_is_not_connected_again_when_it_shows() {
    let plain = crate::text::Text::plain;
    for refusal in [
        Error::Invalid("You cannot open this terminal.".to_owned()),
        Error::from(crate::network::Error::Trust(plain("Not trusted."))),
        Error::from(crate::network::Error::Backend {
            status: 403,
            message: plain("Refused."),
            limit: None,
        }),
        Error::from(crate::network::Error::SignedOut),
    ] {
        let (mut runtime, _root) = registry_fixture();
        let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
        let id = remote.id;
        runtime.replace_remotes(vec![remote]);
        let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
        show(&mut runtime, consumer, &lifetime, &[id]);
        runtime
            .apply_for_consumer(&open_remote(id), consumer, lifetime.clone())
            .unwrap();
        connected(&mut runtime, id, Err(refusal));
        assert_eq!(remote_state(&runtime, id).0, ConnectionState::Blocked);
        runtime.replace_remotes(vec![runtime.listed[&id].clone()]);
        show(&mut runtime, consumer, &lifetime, &[]);
        show(&mut runtime, consumer, &lifetime, &[id]);
        assert_eq!(runtime.remote_state(id), ConnectionState::Blocked);
    }
}

fn details_from(runtime: &Runtime, computer: &str, details: Value) -> Job {
    let mut answer = json!({"type":"session.result","requestId":Uuid::now_v7().to_string(),
        "operation":"session.details","detailsVersion":7});
    answer["details"] = details;
    asked_computer(runtime, computer, Ok(answer))
}

fn asked_computer(runtime: &Runtime, computer: &str, result: Result<Value>) -> Job {
    Job {
        scope: runtime.scope.clone(),
        completion: Completion::SessionDetails {
            device: computer.to_owned(),
            result,
        },
    }
}

fn on_screen(runtime: &mut Runtime, app: Uuid, lifetime: &CancellationToken, shown: bool) {
    runtime.see(
        app,
        Shown {
            lifetime: lifetime.clone(),
            ids: BTreeSet::new(),
            watching: shown,
            on_screen: shown,
        },
    );
}

fn shown(runtime: &Runtime, remote: &RemoteSession) -> Option<String> {
    runtime
        .entries()
        .into_iter()
        .find(|entry| entry.id == remote.id.to_string())
        .and_then(|entry| entry.activity)
}

#[tokio::test]
async fn details_from_another_computer_fill_only_its_sessions_and_an_open_view_keeps_its_own() {
    let (mut runtime, _root) = registry_fixture();
    sign_in(&mut runtime, true);
    let (api, web, desk) = (
        my_terminal("laptop"),
        my_terminal("laptop"),
        my_terminal("desk"),
    );
    let friends = RemoteSession {
        host_device_id: "laptop".to_owned(),
        ..remote_session(Uuid::now_v7(), Uuid::now_v7())
    };
    runtime.replace_remotes(vec![
        api.clone(),
        web.clone(),
        desk.clone(),
        friends.clone(),
    ]);
    on_screen(
        &mut runtime,
        Uuid::now_v7(),
        &CancellationToken::new(),
        true,
    );
    runtime.watch_details();
    runtime.jobs.shutdown().await;
    let folder =
        |runtime: &Runtime, remote: &RemoteSession| runtime.remotes[&remote.id].working_dir.clone();
    let fix = json!({"sessionId":api.id,"workingDir":"/srv/api","summary":"Fix the sign-in page"});
    for refused in [
        json!([{"sessionId":"api","workingDir":"/srv/api"}, fix.clone()]),
        json!([{"sessionId":api.id,"workingDir":"srv/api"}]),
        json!([{"sessionId":api.id,"workingDir":"/srv/a\u{0}pi"}]),
        json!([{"sessionId":api.id,"workingDir":format!("/{}", "a".repeat(4096))}]),
        json!([{"sessionId":api.id,"summary":"Fix the\u{200b} sign-in page"}]),
        json!([{"sessionId":api.id,"summary":"a".repeat(513)}]),
        json!([{"sessionId":api.id,"summary":"Fix the sign-in page","program":"vim"}]),
        json!(
            (0..MAX_SESSIONS)
                .map(|_| json!({"sessionId":Uuid::now_v7(),"workingDir":"/srv"}))
                .chain([fix])
                .collect::<Vec<_>>()
        ),
    ] {
        runtime.complete(details_from(&runtime, "laptop", refused));
        assert_eq!(
            (folder(&runtime, &api), shown(&runtime, &api)),
            (None, None)
        );
    }

    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([
            {"sessionId":api.id,"workingDir":"/srv/api","summary":"Fix the sign-in page","program":"claude"},
            {"sessionId":web.id,"workingDir":r"C:\srv\web","summary":"Write the release notes","program":"codex"},
            {"sessionId":desk.id,"workingDir":"/srv/desk","summary":"Tidy the desk"},
            {"sessionId":friends.id,"workingDir":"/home/friend","summary":"Plan the trip"},
        ]),
    ));
    assert_eq!(folder(&runtime, &api).as_deref(), Some("/srv/api"));
    assert_eq!(
        shown(&runtime, &api).as_deref(),
        Some("Fix the sign-in page")
    );
    assert_eq!(folder(&runtime, &web).as_deref(), Some(r"C:\srv\web"));
    assert_eq!(
        shown(&runtime, &web).as_deref(),
        Some("Write the release notes")
    );
    for other in [&desk, &friends] {
        assert_eq!(
            (folder(&runtime, other), shown(&runtime, other)),
            (None, None)
        );
    }

    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([{"sessionId":web.id,"summary":"Publish the release","program":"codex"}]),
    ));
    assert_eq!(folder(&runtime, &api).as_deref(), Some("/srv/api"));
    assert_eq!(
        shown(&runtime, &api),
        None,
        "a session that its computer shows nothing for now shows nothing here"
    );
    assert_eq!(
        shown(&runtime, &web).as_deref(),
        Some("Publish the release")
    );

    let (connection, _requests, _updates) = crate::network::test_remote_connection(web.clone());
    install_remote(&mut runtime, connection);
    runtime.change(SessionChange::Metadata {
        id: web.id,
        incarnation: web.incarnation_id,
        instance_id: runtime.remote(web.id).unwrap().instance_id,
        metadata: crate::terminal::TerminalMetadata {
            directory: Some("/srv/web/docs".to_owned()),
            title: Some("Ship the release".to_owned()),
            program: Some("codex".to_owned()),
            ..Default::default()
        },
    });
    runtime.complete(details_from(
        &runtime,
        "laptop",
        json!([{"sessionId":web.id,"workingDir":"/srv/web","summary":"Publish the release","program":"codex"}]),
    ));
    assert_eq!(folder(&runtime, &web).as_deref(), Some("/srv/web/docs"));
    assert_eq!(shown(&runtime, &web).as_deref(), Some("Ship the release"));

    let mut events = runtime.events.subscribe();
    let mut list = |runtime: &mut Runtime, after: Option<u64>| {
        let list = Command::ListSessionDetails {
            request_id: Uuid::now_v7().to_string(),
            after,
        };
        runtime
            .expect_answer(&list, Uuid::now_v7(), CancellationToken::new())
            .unwrap();
        runtime.apply(&list).unwrap();
        std::iter::from_fn(|| events.try_recv().ok())
            .map(|event| serde_json::to_value(event).unwrap())
            .find(|event| event["requestId"] == list.request_id())
            .unwrap()
    };
    let answer = list(&mut runtime, None);
    assert_eq!(
        answer["details"],
        json!([]),
        "a device tells nothing about the sessions of other computers"
    );
    let version = answer["detailsVersion"].as_u64();
    let unchanged = list(&mut runtime, version);
    assert_eq!(
        (
            unchanged.get("details"),
            unchanged["detailsVersion"].as_u64()
        ),
        (None, version),
        "a device that has the details of this version gets none"
    );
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
            runtime.change(SessionChange::Metadata {
                id: terminal.id,
                incarnation: terminal.incarnation_id,
                instance_id: runtime.remote(terminal.id).unwrap().instance_id,
                metadata: crate::terminal::TerminalMetadata {
                    screen_available,
                    ..Default::default()
                },
            });
            (requests, updates)
        },
    );
    runtime.replace_remotes(terminals);
    runtime.jobs.shutdown().await;
    assert!(runtime.remotes[&desktop.id].shows_screen);
    assert!(
        !runtime.remotes[&server.id].shows_screen,
        "a computer that cannot share its screen, such as a server without a desktop"
    );
    assert!(
        !runtime.remotes[&friends.id].shows_screen,
        "the computer of a friend"
    );
}
