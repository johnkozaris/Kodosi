use kodosi_os::process::Identity;
use tokio::sync::watch;

use super::*;
use crate::{
    canvas::screen::ScreenHost,
    desktop::host::{
        Caller,
        guest::{Origin, serve},
        lock,
    },
};

#[tokio::test(start_paused = true)]
async fn forwarded_control_is_private_to_its_viewer_and_does_not_lose_stop_receipts() {
    let root = tempfile::tempdir().unwrap();
    let host = || {
        Desktop::new(
            root.path(),
            ScreenHost::new(root.path(), watch::channel(None).1),
        )
    };
    let source = host().session();
    let id = Uuid::now_v7();
    let target = host().channel(Some(Origin::new(
        id,
        "studio".into(),
        CancellationToken::new(),
    )));
    let (sender, to_target) = mpsc::channel(1);
    let (to_source, receiver) = mpsc::channel(1);
    tokio::spawn(serve(
        target.clone(),
        PipeEnds {
            sender: to_source,
            receiver: to_target,
        },
    ));
    let route = Route::connected(
        &source,
        DesktopComputer {
            device: "mini".into(),
            name: "Mini".into(),
        },
        id,
        CancellationToken::new(),
        PipeEnds { sender, receiver },
    );
    let connection = Uuid::now_v7();
    let phone = CancellationToken::new();
    let viewer = Viewer::Remote {
        connection,
        device: "phone".into(),
        lifetime: phone.clone(),
    };
    let reads = (0..MAX_PENDING).map(|_| route.owner(&viewer, Intent::State {}));
    for reply in futures_util::future::join_all(reads).await {
        reply.unwrap();
    }
    let caller = Caller::Local(Identity::of(std::process::id()).unwrap());
    let mut run = WindowRun::new(&source.channel, caller, id);
    run.route = Some(route);
    let stopped = run.stopped.clone();
    *lock(&source.host.0.run) = Some(run);
    let mut changes = source.subscribe();
    let mut grant = WindowRun::new(&target.channel, Caller::Peer, id);
    let holder = target
        .channel
        .origin
        .as_ref()
        .unwrap()
        .viewer(connection)
        .unwrap();
    let Viewer::Remote { lifetime, .. } = holder.clone() else {
        unreachable!()
    };
    grant.owner = Some(holder);
    grant.state.phase = Phase::Live;
    grant.state.generation = 2;
    *lock(&target.host.0.run) = Some(grant);
    target.channel.changed();
    timeout(CALL, changes.changed()).await.unwrap().unwrap();
    assert!(source.state(&viewer).mine);
    let spectator = source.state(&Viewer::Local);
    assert!(!spectator.mine && !spectator.can_resume && spectator.input_generation.is_none());
    assert_eq!(spectator.computer.unwrap().device, "mini");
    tokio::time::advance(CALL * 3).await;
    phone.cancel();
    timeout(CALL, lifetime.cancelled()).await.unwrap();
    assert!(!target.channel.origin.as_ref().unwrap().ended.is_cancelled());
    let route = source.route().unwrap();
    assert!(route.owner(&viewer, Intent::State {}).await.is_err());
    assert!(!route.end.is_cancelled());

    let CanvasAnswer::Desktop { state } = source
        .owner(
            Viewer::Local,
            Intent::Stop {
                run: id.to_string(),
            },
        )
        .await
    else {
        panic!("missing stop receipt")
    };
    assert_eq!(state.phase, Phase::Idle);
    assert_eq!(state.result, Some(Code::Stopped));
    timeout(CALL, stopped.cancelled()).await.unwrap();
    assert!(!source.host.busy() && !target.host.busy());
    assert_eq!(
        source
            .use_tool(caller, "wait", Tool::WaitResume {})
            .await
            .unwrap_err(),
        Code::Stopped
    );
}

#[tokio::test]
async fn physical_input_at_the_destination_ends_the_route_without_remote_handback() {
    let root = tempfile::tempdir().unwrap();
    let host = Desktop::new(
        root.path(),
        ScreenHost::new(root.path(), watch::channel(None).1),
    );
    let id = Uuid::now_v7();
    let session = host.channel(Some(Origin::new(
        id,
        "studio".into(),
        CancellationToken::new(),
    )));
    let mut run = WindowRun::new(&session.channel, Caller::Peer, id);
    run.state.phase = Phase::Agent;
    let stopped = run.stopped.clone();
    let grant = run.grant();
    *lock(&host.0.run) = Some(run);
    session.interrupt(&grant, true, false).await;
    timeout(CALL, stopped.cancelled()).await.unwrap();
    assert!(!host.busy());
    assert_eq!(session.state(&Viewer::Local).result, Some(Code::Stopped));
}

#[tokio::test]
async fn an_offline_space_never_redirects_input_to_the_local_computer() {
    let root = tempfile::tempdir().unwrap();
    let host = Desktop::new(
        root.path(),
        ScreenHost::new(root.path(), watch::channel(None).1),
    );
    let session = host.session();
    let caller = Caller::Local(Identity::of(std::process::id()).unwrap());
    lock(&host.0.computers).push(DesktopComputer {
        device: "mini".into(),
        name: "Mini".into(),
    });
    let Reply::Spaces {
        computer,
        computers,
    } = session
        .use_tool(caller, "devices", Tool::Spaces {})
        .await
        .unwrap()
    else {
        panic!("missing agent destinations")
    };
    assert!(computer.is_none());
    assert_eq!(computers[0].device, "mini");
    lock(&host.0.computers).clear();
    let select = Tool::Focus {
        window: "Editor".into(),
        computer: Some(computers[0].device.clone()),
        find: None,
    };
    assert_eq!(
        session
            .use_tool(caller, "a", select.clone())
            .await
            .unwrap_err(),
        Code::Offline
    );
    assert_eq!(
        session
            .use_tool(Caller::Peer, "b", select.clone())
            .await
            .unwrap_err(),
        Code::Refused
    );
    session.set_shared(true);
    assert_eq!(
        session.use_tool(caller, "c", select).await.unwrap_err(),
        Code::Refused
    );
    assert!(!host.busy());
}
