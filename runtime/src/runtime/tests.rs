#[cfg(feature = "host")]
use std::path::{Path, PathBuf};

use bytes::Bytes;
use serde_json::json;
use tokio::{
    sync::oneshot,
    time::{Instant, timeout},
};

use super::{events::answer, *};
use crate::{
    CommandEnvelope,
    network::{RemoteConnection, TerminalControl},
    protocol::{ConnectionState, SessionStatus},
    terminal::Subscription,
};
#[cfg(feature = "host")]
use crate::{
    network::{BackendReply, SessionSharing},
    terminal::TerminalSession,
};

mod approvals;
mod chat;
#[cfg(feature = "host")]
mod meetings;
#[cfg(feature = "host")]
mod mentions;
#[cfg(feature = "host")]
mod notes;
mod remote;
#[cfg(feature = "host")]
mod restored;
mod video;

#[cfg(unix)]
const SHELL: &str = "/bin/sh";
#[cfg(windows)]
const SHELL: &str = "cmd.exe";
#[cfg(all(unix, feature = "host"))]
const ROOT: &str = "/";
#[cfg(all(windows, feature = "host"))]
const ROOT: &str = r"C:\";

struct TestRuntime {
    handle: RuntimeHandle,
    _storage: tempfile::TempDir,
}

impl TestRuntime {
    async fn new() -> Self {
        let storage = tempfile::tempdir().unwrap();
        let mut config =
            Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
        config.initial_shell = Some(SHELL.to_owned());
        let handle = start(config).await.unwrap();
        Self {
            handle,
            _storage: storage,
        }
    }

    async fn shutdown(&self) {
        self.handle.shutdown().await;
    }

    #[cfg(feature = "host")]
    async fn send(&self, command: Command) {
        let events = self.handle.snapshot().await.unwrap();
        let event = events.first().unwrap();
        self.handle
            .try_send(CommandEnvelope {
                account_user_id: event.account_user_id.clone(),
                account_epoch: event.account_epoch,
                computer: None,
                command,
            })
            .unwrap();
    }

    #[cfg(feature = "host")]
    async fn create(&self) -> (Uuid, Uuid) {
        let (_, mut events) = self.handle.observe().await.unwrap();
        let request = Uuid::now_v7().to_string();
        self.send(Command::CreateSession {
            request_id: request.clone(),
            name: "Test terminal".to_owned(),
            working_dir: None,
            project_id: None,
            resume: None,
            branch: None,
            worktrees: None,
            command: None,
            agent: None,
            prompt: None,
            like: None,
            size: None,
        })
        .await;
        let entry = created(&mut events, &request).await;
        (
            Uuid::parse_str(entry["id"].as_str().unwrap()).unwrap(),
            Uuid::parse_str(entry["incarnationId"].as_str().unwrap()).unwrap(),
        )
    }
}

#[cfg(feature = "host")]
async fn created(events: &mut broadcast::Receiver<Event>, request: &str) -> Value {
    timeout(Duration::from_secs(10), async {
        let mut sessions = Value::Null;
        loop {
            let event = serde_json::to_value(events.recv().await.unwrap()).unwrap();
            assert_ne!(event["type"], "session.error", "{event}");
            if event["type"] == "sessions.snapshot" {
                sessions = event["sessions"].clone();
            }
            if event["type"] == "session.result" && event["requestId"] == request {
                return sessions
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|entry| entry["id"] == event["sessionId"])
                    .cloned()
                    .unwrap();
            }
        }
    })
    .await
    .unwrap()
}

impl Drop for TestRuntime {
    fn drop(&mut self) {
        let handle = self.handle.clone();
        tokio::spawn(async move {
            handle.shutdown().await;
        });
    }
}

#[cfg(all(unix, feature = "host"))]
async fn receive_text(subscription: &mut Subscription, wanted: &[u8]) -> Vec<u8> {
    timeout(Duration::from_secs(10), async {
        let mut received = Vec::new();
        while !received.windows(wanted.len()).any(|part| part == wanted) {
            let frame = subscription
                .data
                .recv()
                .await
                .expect("terminal output stream");
            received.extend_from_slice(&frame.bytes);
        }
        received
    })
    .await
    .expect("terminal output timeout")
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_terminal_on_a_new_branch_keeps_its_folder_until_it_closes_unchanged() {
    async fn start(runtime: &TestRuntime, folder: &Path, branch: &str) -> Value {
        let (_, mut events) = runtime.handle.observe().await.unwrap();
        let request = Uuid::now_v7().to_string();
        runtime
            .send(Command::CreateSession {
                request_id: request.clone(),
                name: branch.to_owned(),
                working_dir: Some(folder.to_string_lossy().into_owned()),
                project_id: None,
                resume: None,
                branch: Some(branch.to_owned()),
                worktrees: None,
                command: None,
                agent: None,
                prompt: None,
                like: None,
                size: None,
            })
            .await;
        created(&mut events, &request).await
    }
    let root = tempfile::tempdir().unwrap();
    let folder = kodosi_os::fs::canonicalize(root.path())
        .unwrap()
        .join("Project");
    std::fs::create_dir(&folder).unwrap();
    for arguments in [
        vec!["init", "--quiet"],
        vec![
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "First",
        ],
    ] {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&folder)
            .args(arguments)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let runtime = TestRuntime::new().await;
    let entry = start(&runtime, &folder, "trial").await;
    let branch_folder = folder.with_file_name("Project-trial");
    assert_eq!(
        entry["workingDir"],
        branch_folder.to_string_lossy().as_ref()
    );
    assert_eq!(entry["repository"], true);
    assert!(branch_folder.join(".git").exists());

    runtime
        .send(Command::CloseSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: entry["id"].as_str().unwrap().to_owned(),
            expected_runtime_incarnation_id: entry["incarnationId"].as_str().unwrap().to_owned(),
        })
        .await;
    start(&runtime, &folder, "open").await;
    let open_folder = folder.with_file_name("Project-open");
    assert!(open_folder.exists());
    runtime.shutdown().await;
    assert!(!branch_folder.exists());
    assert!(open_folder.exists());
    drop(runtime);
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_login_does_not_block_local_terminal_or_runtime_observation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let storage = tempfile::tempdir().unwrap();
    let mut config =
        Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
    config.initial_shell = Some("/bin/sh".to_owned());
    config.oidc_issuer = format!("http://{address}");
    let runtime = TestRuntime {
        handle: start(config).await.unwrap(),
        _storage: storage,
    };
    let (session, incarnation) = runtime.create().await;
    let mut terminal = runtime.handle.subscribe_terminal(session).await.unwrap();
    runtime
        .send(Command::Login {
            browser: None,
            language: None,
            request_id: Uuid::now_v7().to_string(),
        })
        .await;
    let (mut socket, _) = timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    // Require real terminal output while the identity provider still has the
    // request open. Scheduling speed on the test machine is irrelevant.
    let mut sink = tokio::io::sink();
    tokio::select! {
        biased;
        _ = tokio::io::copy(&mut socket, &mut sink) => panic!("login ended before the terminal responded"),
        () = async {
            runtime.handle.observe().await.unwrap();
            runtime
                .handle
                .input(
                    session,
                    incarnation,
                    terminal.connection_id,
                    Bytes::from_static(b"printf 'during-%s\\n' login\n"),
                )
                .unwrap();
            receive_text(&mut terminal, b"during-login").await;
        } => {}
    }
    timeout(Duration::from_secs(12), runtime.shutdown())
        .await
        .expect("shutdown waited for login HTTP timeout");
    drop(runtime);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_epoch_creates_nothing_and_hears_why() {
    let runtime = TestRuntime::new().await;
    let (snapshot, mut events) = runtime.handle.observe().await.unwrap();
    let scope = &snapshot[0];
    let stale = Uuid::now_v7().to_string();
    runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: scope.account_user_id.clone(),
            account_epoch: scope.account_epoch + 1,
            computer: None,
            command: Command::CreateSession {
                request_id: stale.clone(),
                name: "stale".to_owned(),
                working_dir: None,
                project_id: None,
                resume: None,
                branch: None,
                worktrees: None,
                command: None,
                agent: None,
                prompt: None,
                like: None,
                size: None,
            },
        })
        .unwrap();
    runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: scope.account_user_id.clone(),
            account_epoch: scope.account_epoch,
            computer: None,
            command: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
        })
        .unwrap();
    timeout(Duration::from_secs(2), async {
        let mut refused = false;
        loop {
            let event = events.recv().await.unwrap();
            if event.event.kind() == "session.error" {
                assert_eq!(event.event.request_id(), Some(stale.as_str()));
                assert_eq!(event.recipient, Some(runtime.handle.consumer()));
                refused = true;
            }
            if event.event.kind() == "sessions.snapshot" {
                assert!(refused);
                break;
            }
        }
    })
    .await
    .unwrap();
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let sessions = snapshot
        .iter()
        .find(|event| event.event.kind() == "sessions.snapshot")
        .unwrap();
    assert_eq!(
        serde_json::to_value(sessions).unwrap()["sessions"],
        serde_json::json!([])
    );
    runtime.shutdown().await;
    drop(runtime);
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_creation_reuses_only_an_identical_request_and_publishes_before_reply() {
    let runtime = TestRuntime::new().await;
    let (_, mut events) = runtime.handle.observe().await.unwrap();
    let request_id = Uuid::now_v7().to_string();
    let create = |working_dir| Command::CreateSession {
        request_id: request_id.clone(),
        name: "ordered".to_owned(),
        working_dir,
        project_id: None,
        resume: None,
        branch: None,
        worktrees: None,
        command: None,
        agent: None,
        prompt: None,
        like: None,
        size: None,
    };
    // The duplicate may arrive while the first request is still in progress.
    // Once creation finishes, the same request must return the very same id.
    runtime.send(create(None)).await;
    runtime.send(create(None)).await;
    let mut listed = None;
    let mut created = None;
    timeout(Duration::from_secs(10), async {
        for attempt in 0..4 {
            match attempt {
                2 => runtime.send(create(None)).await,
                3 => runtime.send(create(Some(ROOT.into()))).await,
                _ => {}
            }
            loop {
                let event = events.recv().await.unwrap().event;
                if let crate::EventBody::SessionsSnapshot { sessions } = &event {
                    listed = sessions
                        .iter()
                        .find(|s| s.name == "ordered")
                        .map(|s| s.id.clone());
                }
                if event.request_id() != Some(&request_id) || !event.is_answer() {
                    continue;
                }
                match event {
                    crate::EventBody::SessionResult {
                        session_id: Some(id),
                        ..
                    } if attempt < 3 => {
                        assert_eq!(listed.as_ref(), Some(&id));
                        assert_eq!(created.get_or_insert(id.clone()), &id);
                    }
                    crate::EventBody::SessionError { .. } if attempt == 0 || attempt == 3 => {}
                    _ => panic!("unexpected creation receipt for attempt {attempt}"),
                }
                break;
            }
        }
    })
    .await
    .expect("missing creation receipt");
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let count = snapshot.iter().find_map(|event| match &event.event {
        crate::EventBody::SessionsSnapshot { sessions } => Some(sessions.len()),
        _ => None,
    });
    assert_eq!(count, Some(1));
    runtime.shutdown().await;
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn generic_terminal_command_cannot_bypass_subscription_admission() {
    let runtime = TestRuntime::new().await;
    let (session, incarnation) = runtime.create().await;
    let snapshot = runtime.handle.snapshot().await.unwrap();
    let error = runtime
        .handle
        .try_send(CommandEnvelope {
            account_user_id: snapshot[0].account_user_id.clone(),
            account_epoch: snapshot[0].account_epoch,
            computer: None,
            command: Command::Focus {
                request_id: Uuid::now_v7().to_string(),
                session_id: session.to_string(),
                expected_runtime_incarnation_id: incarnation.to_string(),
                client_id: Uuid::now_v7().to_string(),
                subscription_generation: 1,
                returning: false,
            },
        })
        .unwrap_err();
    assert!(matches!(error, Error::Invalid(_)));
    runtime.shutdown().await;
    drop(runtime);
}

pub(super) fn registry_fixture() -> (Runtime, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let config = Config::isolated(&kodosi_os::fs::canonicalize(root.path()).unwrap()).unwrap();
    #[cfg(feature = "host")]
    let (data_root, launcher) = (config.data_root.clone(), launcher(&config));
    let parts = Parts {
        network: backend(&config).unwrap(),
        events: broadcast::channel(256).0,
        changes: mpsc::channel(128).0,
        details: watch::channel(0).0,
        #[cfg(not(feature = "host"))]
        dosi: crate::dosi::Chat::load(&config.data_root).0,
        #[cfg(feature = "host")]
        dosi: dosi_engine(&config, &launcher).0,
        #[cfg(feature = "host")]
        dosi_live: watch::channel(0).0,
        #[cfg(feature = "host")]
        launcher,
        #[cfg(feature = "host")]
        restore: restore::Restore::load(&data_root),
        #[cfg(feature = "host")]
        links: crate::chat::Links::unserved(),
        #[cfg(feature = "host")]
        services: crate::canvas::CanvasServices::new(&data_root, true, watch::channel(None).1),
        #[cfg(feature = "talk")]
        talk: Arc::default(),
    };
    let mut runtime = Runtime::new(config, parts);
    runtime.scope.epoch = 0;
    runtime.person = Some("Ana".to_owned());
    runtime.initializing = false;
    runtime.host = Some(crate::HostKind::Background);
    #[cfg(feature = "host")]
    {
        runtime.power = power::Power::unheld(&data_root);
    }
    (runtime, root)
}

fn remote_session(id: Uuid, incarnation_id: Uuid) -> RemoteSession {
    RemoteSession {
        id,
        incarnation_id,
        name: "Remote".to_owned(),
        owner_user_id: Uuid::now_v7().to_string(),
        owner_name: "Friend".to_owned(),
        host_device_id: "other-device".to_owned(),
        host_name: "Other computer".to_owned(),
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

fn changes_of(runtime: &mut Runtime) -> mpsc::Receiver<SessionChange> {
    let (changes, receiver) = mpsc::channel(128);
    runtime.changes = changes;
    receiver
}

async fn loop_fixture() -> (Runtime, tempfile::TempDir, mpsc::Receiver<SessionChange>) {
    let (mut runtime, root) = registry_fixture();
    drop(runtime.network.initialize().await);
    let changes = changes_of(&mut runtime);
    (runtime, root, changes)
}

async fn start_loop(
    mut runtime: Runtime,
    changes: mpsc::Receiver<SessionChange>,
) -> (mpsc::Sender<Request>, tokio::task::JoinHandle<()>) {
    while runtime.jobs.join_next().await.is_some() {}
    let (requests, receiver) = mpsc::channel(COMMAND_CAPACITY);
    let network_events = runtime.network.events();
    let (_dosi, dosi) = mpsc::channel(1);
    let looping = tokio::spawn(Box::pin(runtime.run(
        receiver,
        changes,
        network_events,
        dosi,
        #[cfg(feature = "host")]
        None,
    )));
    (requests, looping)
}

#[cfg(feature = "host")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_device_gets_answers_only_to_the_choices_of_a_new_terminal() {
    let runtime = TestRuntime::new().await;
    runtime.create().await;
    let caller = runtime.handle.command_client(Origin::Device);
    let asked = Uuid::now_v7().to_string();
    let answer = caller
        .answer_call(json!({"type":"folders.list","requestId":asked}))
        .await;
    assert_eq!(answer["type"], "folders.result", "{answer}");
    assert_eq!(answer["requestId"], asked.as_str());
    assert!(answer["folders"]["folders"].is_array());
    let home = &answer["folders"]["home"];
    assert_eq!(answer["folders"]["recent"], json!([home]));
    let opened = caller
        .answer_call(json!({"type":"folders.list","requestId":Uuid::now_v7(),"path":home}))
        .await;
    assert_eq!(&opened["folders"]["path"], home);
    assert_eq!(opened["folders"]["recent"], json!([]));
    for (request, refused) in [
        (
            json!({"type":"session.list","requestId":asked}),
            "session.error",
        ),
        (
            json!({"type":"folders.list","requestId":asked,"later":true}),
            "folders.error",
        ),
    ] {
        let answer = caller.answer_call(request).await;
        assert_eq!(
            (answer["type"].as_str(), answer["requestId"].as_str()),
            (Some(refused), Some(asked.as_str()))
        );
    }
    drop(caller);
    runtime.shutdown().await;
    drop(runtime);
}

#[tokio::test(start_paused = true)]
async fn a_client_that_goes_lets_go_of_the_terminals_that_it_opened_at_once() {
    let (mut runtime, _root, changes) = loop_fixture().await;
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![remote.clone()]);
    let (client, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let (_view, updates) = open_shown(&mut runtime, &remote, client, &lifetime).await;
    let terminal = runtime.remote(remote.id).unwrap().clone();
    let shows = CommandEnvelope {
        account_user_id: runtime.scope.user.clone(),
        account_epoch: runtime.scope.epoch,
        computer: None,
        command: Command::Visible {
            request_id: Uuid::now_v7().to_string(),
            session_ids: vec![remote.id.to_string()],
            watching: true,
            on_screen: false,
        },
    };
    let mut events = runtime.events.subscribe();
    let (requests, looping) = start_loop(runtime, changes).await;
    requests
        .send(Request::Command {
            envelope: shows,
            consumer: client,
            lifetime: lifetime.clone(),
            origin: Origin::App,
        })
        .await
        .unwrap();
    while events.recv().await.unwrap().recipient != Some(client) {}
    lifetime.cancel();
    timeout(Duration::from_secs(5), updates.closed())
        .await
        .expect("the terminal is let go");
    assert!(terminal.is_closed());
    looping.abort();
}

#[tokio::test]
async fn a_stream_of_document_parts_leaves_room_for_the_requests_of_its_client() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let (user, epoch) = (runtime.scope.user.clone(), runtime.scope.epoch);
    let envelope = |command| CommandEnvelope {
        account_user_id: user.clone(),
        account_epoch: epoch,
        computer: None,
        command,
    };
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let pipe = Uuid::now_v7().to_string();
    for _ in 0..=super::events::MAX_ANSWERS {
        let part = Command::DocumentSend {
            request_id: Uuid::now_v7().to_string(),
            pipe: pipe.clone(),
            more: false,
            data: String::new(),
        };
        runtime.command(&envelope(part), consumer, lifetime.clone(), Origin::App);
    }
    let visible = Command::Visible {
        request_id: Uuid::now_v7().to_string(),
        session_ids: Vec::new(),
        watching: true,
        on_screen: false,
    };
    runtime.command(&envelope(visible), consumer, lifetime, Origin::App);
    let answers: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| (event.event.kind(), event.recipient))
        .collect();
    assert_eq!(answers, [("session.result", Some(consumer))]);
    assert!(runtime.answers().is_empty());
}

#[tokio::test]
async fn dosi_reaches_the_new_account_only_after_the_app_can_accept_its_events() {
    for initializing in [false, true] {
        let (mut runtime, _root) = registry_fixture();
        runtime.initializing = initializing;
        let user = Uuid::now_v7().to_string();
        let mut events = runtime.events.subscribe();
        runtime.network.assume_identity(crate::network::Identity {
            user_id: user.clone(),
            device_id: "phone".to_owned(),
            display_name: "You".to_owned(),
            enrolled: true,
        });
        for reconnecting in [false, true] {
            if reconnecting {
                runtime.scope.network_generation = runtime.network.generation().wrapping_sub(1);
            }
            runtime.network_event(BackendEvent {
                generation: runtime.network.generation(),
                user_id: Some(user.clone()),
                event: runtime.network.ready_event(&user, true).into(),
            });
            let mut ready = None;
            let mut snapshots = 0;
            while let Ok(event) = events.try_recv() {
                match event.event.kind() {
                    "auth.ready" => ready = Some(event.account_epoch),
                    "dosi.snapshot" => {
                        assert_eq!(event.account_user_id.as_ref(), Some(&user));
                        assert_eq!(Some(event.account_epoch), ready);
                        snapshots += 1;
                    }
                    _ => {}
                }
            }
            assert_eq!(snapshots, 1);
        }
    }
}

#[tokio::test]
async fn an_app_that_fell_behind_gets_the_whole_state_again_also_after_an_account_change() {
    let (mut runtime, _root) = registry_fixture();
    let mut events = runtime.events.subscribe();
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    let resync = CommandEnvelope {
        account_user_id: Some("an account that went away".to_owned()),
        account_epoch: runtime.scope.epoch + 1,
        computer: None,
        command: Command::Resync {
            request_id: Uuid::now_v7().to_string(),
        },
    };
    runtime.command(&resync, consumer, lifetime, Origin::App);
    let heard: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|event| (event.event.kind(), event.recipient, event.account_epoch))
        .collect();
    let snapshot: Vec<_> = runtime
        .snapshot_events()
        .unwrap()
        .iter()
        .map(|event| (event.event.kind(), Some(consumer), runtime.scope.epoch))
        .chain([("app.result", Some(consumer), runtime.scope.epoch)])
        .collect();
    assert_eq!(heard, snapshot);
    assert!(heard.iter().any(|(kind, ..)| *kind == "sessions.snapshot"));
}

#[cfg(feature = "talk")]
#[tokio::test]
async fn catching_up_preserves_the_last_talk_update_and_recovers_a_missed_hangup() {
    use crate::protocol::EventBody;
    let (mut runtime, root) = registry_fixture();
    let line = Arc::new(TalkLine::default());
    line.play_through(Arc::new(|_, _| {}));
    runtime.talk = talk::Talks::new(line);
    let recovered = |runtime: &Runtime| {
        runtime
            .snapshot_events()
            .unwrap()
            .into_iter()
            .find_map(|event| match event.event {
                EventBody::TalkState { talk, .. } => Some(talk),
                _ => None,
            })
    };
    for _ in 0..2 {
        runtime
            .talk_command(&Command::TalkStart {
                request_id: Uuid::now_v7().to_string(),
                device: None,
                models: root.path().display().to_string(),
                speech: None,
                languages: vec![],
            })
            .unwrap();
        assert_eq!(recovered(&runtime), None);
        runtime.talk_input(TalkInput::Words {
            done: String::new(),
            pending: "hello".to_owned(),
            from: 0.0,
            to: 0.5,
            settled: false,
        });
        assert_eq!(recovered(&runtime).flatten().unwrap().words, "hello");
        runtime.talk_end(None);
        assert_eq!(recovered(&runtime), Some(None));
    }
}

struct OpenDocument {
    pipe: Uuid,
    consumer: Uuid,
    lifetime: CancellationToken,
    events: mpsc::Receiver<Event>,
}

pub(super) const ANA: Option<&str> = Some("ana");

pub(super) fn session(id: &str, fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": id, "kind": "remote", "connectionState": "connected", "ownerUserId": "ana",
        "hostDeviceId": "studio",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    listed_session(entry)
}

pub(super) fn listed_session(fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": Uuid::nil(), "incarnationId": Uuid::nil(), "kind": "local", "name": "Build",
        "isOwner": true, "status": "running", "connectionState": "local", "prompt": false,
        "repository": false, "working": false, "sharedWith": [], "attention": false,
        "unread": false, "connectedUsers": [], "hidden": false, "look": "dark",
        "shownFace": "terminal",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    serde_json::from_value(entry).unwrap()
}

fn as_client(runtime: &Runtime, command: Command) -> CommandEnvelope {
    CommandEnvelope {
        account_user_id: runtime.scope.user.clone(),
        account_epoch: runtime.scope.epoch,
        computer: None,
        command,
    }
}

fn open_pipe(runtime: &mut Runtime, session: Uuid, key: &str) -> OpenDocument {
    open_pipe_as(runtime, session, key, Origin::App)
}

fn open_pipe_as(runtime: &mut Runtime, session: Uuid, key: &str, origin: Origin) -> OpenDocument {
    let (consumer, lifetime) = joined(runtime, origin);
    let (own, events) = mpsc::channel(64);
    runtime.direct.insert(consumer, own);
    let pipe = Uuid::now_v7();
    let open = Command::DocumentOpen {
        request_id: Uuid::now_v7().to_string(),
        session_id: session.to_string(),
        pipe: pipe.to_string(),
        key: key.to_owned(),
    };
    runtime.command(
        &as_client(runtime, open),
        consumer,
        lifetime.clone(),
        origin,
    );
    OpenDocument {
        pipe,
        consumer,
        lifetime,
        events,
    }
}

async fn attempt_finished(runtime: &mut Runtime) {
    while !opens_pipe(runtime).await {}
}

async fn opens_pipe(runtime: &mut Runtime) -> bool {
    let job = runtime.jobs.join_next().await.unwrap().unwrap();
    let document = matches!(job.completion, Completion::Document { .. });
    runtime.complete(job);
    document
}

async fn pipe_opened(
    requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>,
) -> mpsc::Sender<Vec<u8>> {
    loop {
        if let crate::network::TestRemoteRequest::PipeOpen { frames, .. } =
            requests.recv().await.unwrap()
        {
            return frames;
        }
    }
}

async fn pipe_part(requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>) -> Bytes {
    loop {
        if let crate::network::TestRemoteRequest::PipeData { part, .. } =
            requests.recv().await.unwrap()
        {
            return part;
        }
    }
}

async fn pipe_ended(runtime: &mut Runtime, changes: &mut mpsc::Receiver<SessionChange>) {
    loop {
        let change = changes.recv().await.unwrap();
        if matches!(change, SessionChange::PipeEnded { .. }) {
            runtime.change(change);
            return;
        }
    }
}

async fn heard(document: &mut OpenDocument) -> Event {
    document.events.recv().await.unwrap()
}

fn first_snapshot() -> crate::network::RemoteUpdate {
    let mut terminal =
        ghostty_vt::Terminal::new(20, 4, ghostty_vt::TerminalPolicy::default()).unwrap();
    let snapshot = terminal
        .snapshot(crate::terminal::snapshot_limits(u64::MAX))
        .unwrap();
    crate::network::RemoteUpdate::Checkpoint {
        checkpoint: crate::terminal::Checkpoint::new(snapshot, false).unwrap(),
        next_sequence: 0,
    }
}

type RemoteState = (ConnectionState, SessionStatus, Option<crate::text::Text>);

fn remote_state(runtime: &Runtime, id: Uuid) -> RemoteState {
    let entry = &runtime.remotes[&id];
    (entry.connection_state, entry.status, entry.message.clone())
}

fn install_remote(runtime: &mut Runtime, link: RemoteConnection) {
    let id = link.session.id;
    runtime
        .apply_for_consumer(&open_remote(id), Uuid::now_v7(), CancellationToken::new())
        .unwrap();
    connected(runtime, id, Ok(link));
}

fn connected(runtime: &mut Runtime, id: Uuid, result: Result<RemoteConnection>) {
    let (attempt, _) = runtime.views[&id].attempt().unwrap();
    runtime.complete(Job {
        scope: runtime.scope.clone(),
        completion: Completion::Connected {
            id,
            attempt,
            result,
        },
    });
}

async fn open_view(
    runtime: &mut Runtime,
    remote: &RemoteSession,
) -> (
    Subscription,
    mpsc::Receiver<crate::network::TestRemoteRequest>,
    mpsc::Sender<crate::network::RemoteUpdate>,
) {
    let id = remote.id;
    runtime.replace_remotes(vec![remote.clone()]);
    runtime
        .apply_for_consumer(
            &Command::OpenRemote {
                request_id: Uuid::now_v7().to_string(),
                session_id: id.to_string(),
            },
            Uuid::now_v7(),
            CancellationToken::new(),
        )
        .unwrap();
    let (connection, mut requests, updates) =
        crate::network::test_remote_connection(remote.clone());
    connected(runtime, id, Ok(connection));
    assert_eq!(
        remote_state(runtime, id),
        (ConnectionState::Connected, SessionStatus::Running, None)
    );
    let view = runtime.remote(id).unwrap().subscribe();
    requests.recv().await.unwrap();
    updates.send(first_snapshot()).await.unwrap();
    (view.await.unwrap(), requests, updates)
}

#[test]
fn every_command_can_fail_with_an_answer_that_its_app_can_read() {
    for sample in crate::protocol::tests::commands() {
        let envelope: CommandEnvelope =
            serde_json::from_value(crate::protocol::tests::envelope(sample)).unwrap();
        let failed = answer(&envelope.command, Err(&Error::Busy));
        assert!(
            crate::protocol::EventBody::new(failed.clone()).is_ok(),
            "{failed}"
        );
    }
}

async fn complete_next_job(runtime: &mut Runtime) {
    let job = runtime.jobs.join_next().await.unwrap().unwrap();
    runtime.complete(job);
}

async fn complete_next_job_for_an_account_that_left(runtime: &mut Runtime) {
    let mut job = runtime.jobs.join_next().await.unwrap().unwrap();
    job.scope.epoch += 1;
    runtime.complete(job);
}

pub(super) fn sign_in(runtime: &mut Runtime, enrolled: bool) {
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled,
    });
    runtime.scope.user = Some("owner".to_owned());
}

#[cfg(feature = "host")]
#[tokio::test]
async fn shutdown_keeps_the_last_launcher_choice_even_when_the_reply_is_cancelled() {
    use crate::agents::{Agent, AgentChoiceChange, Launcher};

    let (mut runtime, _root) = registry_fixture();
    for agent in [Agent::Claude, Agent::Codex] {
        runtime
            .apply(&Command::ChooseAgent {
                request_id: Uuid::now_v7().to_string(),
                change: AgentChoiceChange::Tab { agent: Some(agent) },
            })
            .unwrap();
    }
    runtime.stop(false).await;

    let config = &runtime.config;
    let reopened = Launcher::load(&config.data_root, &config.home, &creation::shell(config));
    assert_eq!(reopened.choice().agent, Some(Agent::Codex));
}

#[tokio::test]
async fn reordering_visible_sessions_keeps_the_saved_place_of_an_unread_session() {
    let root = tempfile::tempdir().unwrap();
    let mut order = order::Order::load(root.path());
    let mut entries = ["a", "b", "c"].map(|id| session(id, json!({"unread": id == "b"})));
    order.arrange(ANA, &["c".into(), "a".into()], &entries);
    order.saved().await;
    order::Order::load(root.path()).sort(ANA, &mut entries);
    assert_eq!(entries.map(|entry| entry.id), ["c", "b", "a"]);
}

#[tokio::test]
async fn a_known_empty_project_does_not_swallow_the_first_unread_post_after_restart() {
    let (mut runtime, root) = registry_fixture();
    sign_in(&mut runtime, true);
    let project = Uuid::now_v7().to_string();
    let unread = |runtime: &mut Runtime| {
        runtime.with_unread(json!({"projects":[{"id":project}]}))["projects"][0]["unread"] == true
    };
    runtime.content_changed(&json!({"projectId":project,"messages":[]}));
    runtime.projects.seen.saved().await;
    runtime.projects.seen = project_seen::ProjectSeen::load(&root.path().join("core"));
    let post = json!({"projectId":project,"messages":[{"position":1,"authorId":"ana"}]});
    runtime.content_changed(&post);
    assert!(unread(&mut runtime));
    runtime.see_project(&project, 1, true).unwrap();
    assert!(!unread(&mut runtime));

    runtime.scope.user = Some("another".to_owned());
    runtime.projects.latest.clear();
    runtime.content_changed(&post);
    assert!(
        !unread(&mut runtime),
        "initial history belongs to the new account"
    );
    runtime.content_changed(
        &json!({"projectId":project,"messages":[{"position":2,"authorId":"ana"}]}),
    );
    assert!(unread(&mut runtime));
}

fn my_terminal(computer: &str) -> RemoteSession {
    RemoteSession {
        owner_user_id: "owner".to_owned(),
        owner_name: "You".to_owned(),
        host_device_id: computer.to_owned(),
        host_name: computer.to_owned(),
        ..remote_session(Uuid::now_v7(), Uuid::now_v7())
    }
}

fn joined(runtime: &mut Runtime, origin: Origin) -> (Uuid, CancellationToken) {
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    runtime.know_consumer(consumer, origin, &lifetime);
    (consumer, lifetime)
}

fn heard_by(events: &mut broadcast::Receiver<Event>) -> Vec<(Option<Uuid>, Value)> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| event.event.kind() != "sessions.snapshot")
        .map(|event| {
            let mut value = serde_json::to_value(&event).unwrap();
            crate::text::render(&mut value, crate::text::Language::English);
            (event.recipient, value)
        })
        .collect()
}

#[cfg(all(unix, feature = "host"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_browser_uses_the_owners_sign_ins_only_while_the_session_is_private() {
    let (mut runtime, storage) = registry_fixture();
    let (id, terminal, project) = shared_agent(&mut runtime, storage.path()).await;
    let incarnation = terminal.incarnation_id;
    let generation = runtime.network.generation();
    let scope = runtime.scope.clone();
    let shared = terminal.canvas.desktop.sharing();
    for project_id in [None, Some(project)] {
        let joins = project_id.is_some();
        let command = Command::AttachSession {
            request_id: Uuid::now_v7().to_string(),
            session_id: id.to_string(),
            expected_runtime_incarnation_id: incarnation.to_string(),
            project_id: project_id.clone(),
            expected_project_id: runtime.local[&id].entry.project_id.clone(),
            expected_user_ids: vec![],
        };
        runtime.publications.administering.insert(id);
        runtime.sharing_changed(SessionSharing {
            session: id,
            incarnation,
            shared_with: vec![],
            project: project_id
                .as_ref()
                .map(|project| Uuid::parse_str(project).unwrap()),
            project_sequence: 1,
        });
        let reply = BackendReply {
            generation,
            user_id: runtime.network.identity().map(|identity| identity.user_id),
            events: Vec::new(),
            answered_later: false,
        };
        runtime.network_completed(&scope, &command, true, generation, Ok(reply));
        assert_eq!(runtime.local[&id].entry.project_id, project_id);
        assert_eq!(*shared.borrow(), joins);
    }
    let refused = Err(Error::Invalid("gone".to_owned()));
    runtime.published(id, incarnation, true, refused, true);
    assert!(!*shared.borrow());
    terminal.close().await.unwrap();
}

#[cfg(all(unix, feature = "host"))]
fn stand_in_canvas() -> crate::canvas::CanvasHandle {
    let folder = std::env::temp_dir();
    let services = crate::canvas::CanvasServices::new(&folder, true, watch::channel(None).1);
    crate::canvas::CanvasHandle::spawn(Uuid::now_v7(), &folder, services)
}

#[cfg(all(unix, feature = "host"))]
async fn shared_agent(runtime: &mut Runtime, storage: &Path) -> (Uuid, TerminalSession, String) {
    let id = Uuid::now_v7();
    let terminal = TerminalSession::spawn(
        id,
        Uuid::now_v7(),
        PathBuf::from(SHELL),
        vec![
            "-c".to_owned(),
            "printf '\\033]7501;state=working:app=claude-code\\007'; exec /bin/cat".to_owned(),
        ],
        storage.to_owned(),
        None,
        None,
        Vec::new(),
        Default::default(),
        stand_in_canvas(),
        crate::chat::SessionChat::alone(),
        runtime.look.watch(),
        std::env::temp_dir().join(Uuid::now_v7().to_string()),
        runtime.changes.clone(),
    )
    .await
    .unwrap();
    let project = Uuid::now_v7().to_string();
    let mut entry = listed_session(
        json!({"id": id, "incarnationId": terminal.incarnation_id, "sharedWith": ["ana"], "projectId": project, "projectName": "Launch"}),
    );
    entry.program = Some("claude".to_owned());
    runtime.local.insert(
        id,
        Local {
            terminal: terminal.clone(),
            entry,
            creation: Command::ListSessions {
                request_id: Uuid::now_v7().to_string(),
            },
            published: true,
            project_sequence: 0,
            branch: None,
            wanted: None,
            conversation: restore::Conversation::default(),
            changed: crate::agents::AgentSettings::default(),
            runs: None,
            account_folder: None,
            marked: watch::channel(None).0,
            files: (Uuid::now_v7(), PathBuf::new()),
        },
    );
    (id, terminal, project)
}

fn show(runtime: &mut Runtime, consumer: Uuid, lifetime: &CancellationToken, ids: &[Uuid]) {
    runtime.see(
        consumer,
        Shown {
            lifetime: lifetime.clone(),
            ids: ids.iter().map(ToString::to_string).collect(),
            watching: true,
            on_screen: false,
        },
    );
}

async fn open_shown(
    runtime: &mut Runtime,
    remote: &RemoteSession,
    consumer: Uuid,
    lifetime: &CancellationToken,
) -> (Subscription, mpsc::Sender<crate::network::RemoteUpdate>) {
    let id = remote.id;
    show(runtime, consumer, lifetime, &[id]);
    runtime
        .apply_for_consumer(&open_remote(id), consumer, lifetime.clone())
        .unwrap();
    let (connection, mut requests, updates) =
        crate::network::test_remote_connection(remote.clone());
    connected(runtime, id, Ok(connection));
    let view = runtime.remote(id).unwrap().subscribe();
    requests.recv().await.unwrap();
    updates.send(first_snapshot()).await.unwrap();
    (view.await.unwrap(), updates)
}

fn open_remote(id: Uuid) -> Command {
    Command::OpenRemote {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
    }
}

#[cfg(feature = "host")]
#[tokio::test]
async fn dosis_canvas_is_no_session_and_the_canvas_of_dosi_takes_what_dosi_shows() {
    let (mut runtime, root) = registry_fixture();
    let mut changes = changes_of(&mut runtime);
    runtime.keep_dosi_canvas();
    let here = runtime.dosi_canvases();
    let [canvas] = &here[..] else {
        panic!("this computer keeps one canvas for Dosi");
    };
    let id = Uuid::parse_str(&canvas.id).unwrap();
    assert!(canvas.dosi && runtime.entries().is_empty());
    assert!(runtime.canvas_target(id).is_ok() && runtime.target(id).is_err());

    let page = root.path().join("overnight.md");
    std::fs::write(&page, "# Overnight\n").unwrap();
    let shows = as_client(
        &runtime,
        Command::CanvasShow {
            request_id: Uuid::now_v7().to_string(),
            session_id: canvas.id.clone(),
            paths: vec![page.to_string_lossy().into_owned()],
            address: None,
            browser: false,
            screen: None,
            folder: root.path().to_string_lossy().into_owned(),
        },
    );
    runtime.command(
        &shows,
        Uuid::now_v7(),
        CancellationToken::new(),
        Origin::Command,
    );
    complete_next_job(&mut runtime).await;
    let told = timeout(Duration::from_secs(5), changes.recv())
        .await
        .unwrap()
        .unwrap();
    runtime.change(told);
    let on_canvas = runtime.dosi_canvases()[0].canvas.as_ref().expect("canvas");
    assert_eq!(on_canvas.items[0].name, "overnight.md");

    let mut elsewhere = remote_session(Uuid::now_v7(), Uuid::now_v7());
    elsewhere.dosi = true;
    let session = remote_session(Uuid::now_v7(), Uuid::now_v7());
    runtime.replace_remotes(vec![elsewhere, session.clone()]);
    let listed = runtime.entries();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, session.id.to_string());
    assert_eq!(runtime.dosi_canvases().len(), 2);

    let mut out = crate::dosi::Output::default();
    runtime.dosi.turn(false, &mut out);
    runtime.keep_dosi_canvas();
    assert_eq!(runtime.dosi_canvases().len(), 1);
    assert!(runtime.canvas_target(id).is_err());
}
