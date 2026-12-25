use super::*;
use super::{
    framing::{read_frame, read_json, write_frame, write_json},
    server::{endpoint, lock_root},
};
use crate::RuntimeHandle;
use serde_json::json;
use std::path::PathBuf;
use tokio::io::AsyncWriteExt as _;

#[tokio::test]
async fn cancelling_reads_at_any_pair_of_cuts_preserves_both_frames() {
    use futures_util::FutureExt as _;

    let payload = b"hello";
    let mut wire = Vec::new();
    write_frame(&mut wire, payload).await.unwrap();
    let first_frame = wire.len();
    write_frame(&mut wire, b"next").await.unwrap();
    for first in 0..first_frame {
        for second in first..first_frame {
            let (mut writer, input) = tokio::io::duplex(wire.len());
            let mut reader = FrameReader::new(input);
            for part in [&wire[..first], &wire[first..second]] {
                writer.write_all(part).await.unwrap();
                assert!(read_frame(&mut reader).now_or_never().is_none());
            }
            writer.write_all(&wire[second..]).await.unwrap();
            drop(writer);
            assert_eq!(read_frame(&mut reader).await.unwrap(), payload);
            assert_eq!(read_frame(&mut reader).await.unwrap(), b"next");
        }
    }
}

#[tokio::test]
async fn a_host_names_itself_to_another_version_and_stops_for_it() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    let root = kodosi_os::fs::canonicalize(&root).unwrap();
    let mut stream = kodosi_os::ipc::connect(&endpoint(&root).unwrap())
        .await
        .unwrap();
    let older =
        json!({"version":VERSION - 1,"root":crate::config::root_identity(&root),"sessionId":null});
    write_json(&mut stream, &older).await.unwrap();
    let welcome: Welcome = read_json(&mut FrameReader::new(&mut stream)).await.unwrap();
    assert!(welcome.error.is_some());
    assert_eq!(welcome.terminals, 0);
    assert_eq!(
        welcome.host,
        Some(HostDescription {
            pid: std::process::id(),
            kind: HostKind::Background
        })
    );
    write_json(
        &mut stream,
        &ClientRequest::Stop {
            force: false,
            update: false,
        },
    )
    .await
    .unwrap();
    let reply: FromHost = read_json(&mut FrameReader::new(&mut stream)).await.unwrap();
    assert!(matches!(reply, FromHost::Stopping));
    tokio::time::timeout(Duration::from_secs(10), handle.stopped())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_cancelled_restart_releases_the_host_and_a_new_session_blocks_the_retry() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    let snapshot = handle.snapshot().await.unwrap();
    assert_eq!(local_sessions(&snapshot), 0);
    let restart = handle.request_host_stop(false, false).await.unwrap();
    let scope = &snapshot[0];
    handle
        .try_send(
            serde_json::from_value(json!({
                "type":"session.create", "requestId":Uuid::now_v7(), "name":"New terminal",
                "accountEpoch":scope.account_epoch, "accountUserId":scope.account_user_id
            }))
            .unwrap(),
        )
        .unwrap();
    drop(restart);
    assert!(matches!(
        handle.request_host_stop(false, false).await,
        Err(Error::Busy | Error::HostBusy(_))
    ));
    assert!(matches!(
        stop_other_host(&root, false, false).await,
        Err(Error::HostBusy(_))
    ));
    stop_other_host(&root, true, false).await.unwrap();
}

async fn hosted(kind: HostKind) -> (tempfile::TempDir, PathBuf, RuntimeHandle) {
    let storage = tempfile::tempdir().unwrap();
    let mut config =
        crate::Config::isolated(&kodosi_os::fs::canonicalize(storage.path()).unwrap()).unwrap();
    config.host = kind;
    let root = config.data_root.clone();
    let handle = crate::start(config).await.unwrap();
    (storage, root, handle)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_app_itself_allows_sharing_and_resumes_a_window_whatever_a_client_calls_itself() {
    let (_storage, root, handle) = hosted(HostKind::Background).await;
    async fn ask(root: &std::path::Path, kind: ClientKind, mut command: Value) -> String {
        let mut client = Client::connect(root, kind).await.unwrap();
        let scope = client.initial_events[0].clone();
        let request = Uuid::now_v7().to_string();
        command["requestId"] = json!(request);
        command["accountUserId"] = scope["accountUserId"].clone();
        command["accountEpoch"] = scope["accountEpoch"].clone();
        client.command(command).await.unwrap();
        loop {
            if let FromHost::Event { event } = client.next().await.unwrap()
                && let Some(answer) = crate::protocol::answer(&event, &request)
            {
                return answer.unwrap_err();
            }
        }
    }
    let share = json!({"type":"sharing.answer","approvalId":Uuid::now_v7(),"allow":true});
    let resume = json!({"type":"canvas.request","sessionId":Uuid::now_v7(),
        "request":{"type":"desktop","intent":{"do":"resume","run":Uuid::now_v7(),"generation":2}}});
    for kind in [ClientKind::App, ClientKind::Command] {
        assert_eq!(
            ask(&root, kind, resume.clone()).await,
            "Use the Kodosi app to control a window."
        );
        assert_eq!(
            ask(&root, kind, share.clone()).await,
            "Only the Kodosi app can allow sharing."
        );
    }
    #[cfg(target_os = "macos")]
    {
        let (app, _) = serve_into(claim_app(&root).unwrap().unwrap(), true).await;
        assert_eq!(
            ask(&root, ClientKind::App, share).await,
            "This request has already ended."
        );
        assert!(desktop::connect(&root).await.is_some());
        app.shutdown().await;
        assert!(desktop::connect(&root).await.is_none());
    }
    handle.shutdown().await;
}

async fn serve_into(
    claim: AppClaim,
    accept: bool,
) -> (LocalServer, tokio::sync::mpsc::UnboundedReceiver<Value>) {
    let (sender, received) = tokio::sync::mpsc::unbounded_channel();
    let server = serve_activations(claim, move |bytes| {
        sender
            .send(serde_json::from_slice(&bytes).unwrap())
            .unwrap();
        accept
    })
    .await
    .unwrap();
    (server, received)
}

#[tokio::test]
async fn one_app_claims_a_folder_and_later_launches_hand_it_their_request() {
    let root = tempfile::tempdir().unwrap();
    let claim = claim_app(root.path()).unwrap().unwrap();
    assert!(claim_app(root.path()).unwrap().is_none());
    let (server, mut received) = serve_into(claim, true).await;
    let activation = json!({ "route": "kodosi://project/abc", "token": "xdg-token" });
    let mut delivered = activation.clone();
    delivered["appVersion"] = json!(crate::PRODUCT_VERSION);
    for _ in 0..2 {
        let forwarded = forward_activation(root.path(), &activation, Duration::from_secs(5))
            .await
            .unwrap();
        assert!(matches!(forwarded, Forwarded::Delivered));
        assert_eq!(received.recv().await.unwrap(), delivered);
    }
    server.shutdown().await;
    assert!(matches!(
        forward_activation(root.path(), &activation, Duration::from_secs(5))
            .await
            .unwrap(),
        Forwarded::Claimed(_)
    ));
}

#[tokio::test]
async fn a_closing_owner_leaves_requests_unanswered_until_its_claim_passes_on() {
    let root = tempfile::tempdir().unwrap();
    let (server, mut received) = serve_into(claim_app(root.path()).unwrap().unwrap(), false).await;
    let launch = {
        let root = root.path().to_owned();
        tokio::spawn(async move {
            forward_activation(&root, &json!({ "route": null }), Duration::from_secs(5)).await
        })
    };
    assert_eq!(
        received.recv().await.unwrap(),
        json!({ "route": null, "appVersion": crate::PRODUCT_VERSION })
    );
    server.shutdown().await;
    assert!(matches!(
        launch.await.unwrap().unwrap(),
        Forwarded::Claimed(_)
    ));
}

#[test]
fn a_started_host_gets_the_session_environment_and_this_commands_settings() {
    let pairs = |list: &[(&str, &str)]| {
        list.iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect::<Vec<(std::ffi::OsString, std::ffi::OsString)>>()
    };
    let session = pairs(&[("PATH", "/usr/bin"), ("KODOSI_DATA_ROOT", "/session")]);
    let own = pairs(&[
        ("PATH", "/agent/bin"),
        ("GH_TOKEN", "fake"),
        ("KODOSI_DATA_ROOT", "/isolated"),
    ]);
    assert_eq!(
        client::host_environment(session, own),
        pairs(&[("PATH", "/usr/bin"), ("KODOSI_DATA_ROOT", "/isolated")])
    );
}

#[tokio::test(start_paused = true)]
async fn a_restarting_host_waits_for_the_previous_writer_and_keeps_exclusive_access() {
    let storage = tempfile::tempdir().unwrap();
    let root = kodosi_os::fs::canonicalize(storage.path()).unwrap();
    let held = lock_root(&root).unwrap();
    let mut next = std::pin::pin!(lock_data_root(&root));
    assert!(futures_util::poll!(&mut next).is_pending());
    drop(held);
    let _next_owner = next.await.unwrap();
    assert!(matches!(lock_root(&root), Err(Error::HostBusy(_))));
}
