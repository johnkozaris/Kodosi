use bytes::Bytes;
use serde_json::json;
use tokio::{sync::oneshot, time::timeout};

use super::{events::answer, *};
use crate::{
    CommandEnvelope,
    network::{RemoteConnection, TerminalControl},
    protocol::{ConnectionState, SessionStatus},
    terminal::{Subscription, Terminal as _, Told},
};

pub(in crate::runtime) mod approvals;
mod chat;
mod remote;
mod video;

#[cfg(unix)]
pub(in crate::runtime) const SHELL: &str = "/bin/sh";
#[cfg(windows)]
pub(in crate::runtime) const SHELL: &str = "cmd.exe";

pub(in crate::runtime) struct TestRuntime {
    pub(in crate::runtime) handle: RuntimeHandle,
    _storage: tempfile::TempDir,
}

impl TestRuntime {
    pub(in crate::runtime) async fn new() -> Self {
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

    pub(in crate::runtime) async fn shutdown(&self) {
        self.handle.shutdown().await;
    }
}

impl Drop for TestRuntime {
    fn drop(&mut self) {
        let handle = self.handle.clone();
        tokio::spawn(async move {
            handle.shutdown().await;
        });
    }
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

pub(in crate::runtime) fn registry_fixture() -> (Runtime, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let config = Config::isolated(&kodosi_os::fs::canonicalize(root.path()).unwrap()).unwrap();
    let network = backend(&config).unwrap();
    let (data_root, host) = (config.data_root.clone(), config.host);
    let (here, dosi) = here::Here::unopened(config);
    let parts = Parts {
        network,
        events: broadcast::channel(256).0,
        changes: mpsc::channel(128).0,
        here,
        dosi,
    };
    let mut runtime = Runtime::new(&data_root, host, parts);
    runtime.scope.epoch = 0;
    runtime.person = Some("Ana".to_owned());
    runtime.initializing = false;
    runtime.host = Some(crate::HostKind::Background);
    (runtime, root)
}

pub(in crate::runtime) fn remote_session(id: Uuid, incarnation_id: Uuid) -> RemoteSession {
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

pub(in crate::runtime) fn changes_of(runtime: &mut Runtime) -> mpsc::Receiver<SessionChange> {
    let (changes, receiver) = mpsc::channel(128);
    runtime.changes = changes;
    receiver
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

pub(in crate::runtime) struct OpenDocument {
    pipe: Uuid,
    consumer: Uuid,
    lifetime: CancellationToken,
    events: mpsc::Receiver<Event>,
}

pub(in crate::runtime) fn session(id: &str, fields: Value) -> SessionEntry {
    let mut entry = json!({
        "id": id, "kind": "remote", "connectionState": "connected", "ownerUserId": "ana",
        "hostDeviceId": "studio",
    });
    if let (Some(entry), Value::Object(fields)) = (entry.as_object_mut(), fields) {
        entry.extend(fields);
    }
    listed_session(entry)
}

pub(in crate::runtime) fn listed_session(fields: Value) -> SessionEntry {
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

pub(in crate::runtime) fn as_client(runtime: &Runtime, command: Command) -> CommandEnvelope {
    CommandEnvelope {
        account_user_id: runtime.scope.user.clone(),
        account_epoch: runtime.scope.epoch,
        computer: None,
        command,
    }
}

pub(in crate::runtime) fn open_pipe(
    runtime: &mut Runtime,
    session: Uuid,
    key: &str,
) -> OpenDocument {
    open_pipe_as(runtime, session, key, Origin::App)
}

pub(in crate::runtime) fn open_pipe_as(
    runtime: &mut Runtime,
    session: Uuid,
    key: &str,
    origin: Origin,
) -> OpenDocument {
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

pub(in crate::runtime) async fn attempt_finished(runtime: &mut Runtime) {
    while runtime.pipes.values().any(pipes::Kept::opens) {
        complete_next_job(runtime).await;
    }
}

pub(in crate::runtime) async fn pipe_opened(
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

pub(in crate::runtime) async fn pipe_part(
    requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>,
) -> Bytes {
    loop {
        if let crate::network::TestRemoteRequest::PipeData { part, .. } =
            requests.recv().await.unwrap()
        {
            return part;
        }
    }
}

pub(in crate::runtime) async fn pipe_ended(
    runtime: &mut Runtime,
    changes: &mut mpsc::Receiver<SessionChange>,
) {
    loop {
        let change = changes.recv().await.unwrap();
        if matches!(change, SessionChange::PipeEnded { .. }) {
            runtime.change(change);
            return;
        }
    }
}

pub(in crate::runtime) async fn heard(document: &mut OpenDocument) -> Event {
    document.events.recv().await.unwrap()
}

pub(in crate::runtime) fn first_snapshot() -> crate::network::RemoteUpdate {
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

pub(in crate::runtime) type RemoteState =
    (ConnectionState, SessionStatus, Option<crate::text::Text>);

pub(in crate::runtime) fn remote_state(runtime: &Runtime, id: Uuid) -> RemoteState {
    let entry = &runtime.remotes[&id];
    (entry.connection_state, entry.status, entry.message.clone())
}

pub(in crate::runtime) fn install_remote(runtime: &mut Runtime, link: RemoteConnection) {
    let id = link.session.id;
    runtime
        .apply_for_consumer(&open_remote(id), Uuid::now_v7(), CancellationToken::new())
        .unwrap();
    connected(runtime, id, Ok(link));
}

pub(in crate::runtime) fn connected(
    runtime: &mut Runtime,
    id: Uuid,
    result: Result<RemoteConnection>,
) {
    let (attempt, _) = runtime.views[&id].attempt().unwrap();
    runtime.connected(id, attempt, result);
}

pub(in crate::runtime) async fn open_view(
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

pub(in crate::runtime) async fn complete_next_job(runtime: &mut Runtime) {
    let step = timeout(Duration::from_secs(30), runtime.jobs.next())
        .await
        .expect("some work runs");
    step(runtime);
}

pub(in crate::runtime) async fn complete_next_job_for_an_account_that_left(runtime: &mut Runtime) {
    runtime.scope.epoch += 1;
    complete_next_job(runtime).await;
    runtime.scope.epoch -= 1;
}

pub(in crate::runtime) fn sign_in(runtime: &mut Runtime, enrolled: bool) {
    runtime.network.assume_identity(crate::network::Identity {
        user_id: "owner".to_owned(),
        device_id: "this-device".to_owned(),
        display_name: "You".to_owned(),
        enrolled,
    });
    runtime.scope.user = Some("owner".to_owned());
}

pub(in crate::runtime) fn my_terminal(computer: &str) -> RemoteSession {
    RemoteSession {
        owner_user_id: "owner".to_owned(),
        owner_name: "You".to_owned(),
        host_device_id: computer.to_owned(),
        host_name: computer.to_owned(),
        ..remote_session(Uuid::now_v7(), Uuid::now_v7())
    }
}

pub(in crate::runtime) fn joined(
    runtime: &mut Runtime,
    origin: Origin,
) -> (Uuid, CancellationToken) {
    let (consumer, lifetime) = (Uuid::now_v7(), CancellationToken::new());
    runtime.know_consumer(consumer, origin, &lifetime);
    (consumer, lifetime)
}

pub(in crate::runtime) fn heard_by(
    events: &mut broadcast::Receiver<Event>,
) -> Vec<(Option<Uuid>, Value)> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter(|event| event.event.kind() != "sessions.snapshot")
        .map(|event| {
            let mut value = serde_json::to_value(&event).unwrap();
            crate::text::render(&mut value, crate::text::Language::English);
            (event.recipient, value)
        })
        .collect()
}

pub(in crate::runtime) fn show(
    runtime: &mut Runtime,
    consumer: Uuid,
    lifetime: &CancellationToken,
    ids: &[Uuid],
) {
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

pub(in crate::runtime) fn open_remote(id: Uuid) -> Command {
    Command::OpenRemote {
        request_id: Uuid::now_v7().to_string(),
        session_id: id.to_string(),
    }
}
