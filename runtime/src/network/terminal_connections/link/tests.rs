use super::*;

fn connect(link: &Arc<Link>) -> mpsc::UnboundedReceiver<Message> {
    let (control, controls) = mpsc::unbounded_channel();
    let (frames, _waiting) = mpsc::channel(1);
    link.connected(Outgoing {
        runtime: Handle::current(),
        control,
        frames,
    });
    controls
}

fn messages(controls: &mut mpsc::UnboundedReceiver<Message>) -> Vec<Value> {
    let mut messages = Vec::new();
    while let Ok(Message::Text(text)) = controls.try_recv() {
        messages.push(serde_json::from_str(&text).unwrap());
    }
    messages
}

#[tokio::test]
async fn each_new_device_connection_hears_the_terminal_and_then_its_status() {
    let link = Arc::new(Link::default());
    let hosted = link.host(Uuid::now_v7(), Uuid::now_v7());
    let status = TerminalStatus {
        program: Some("claude".to_owned()),
        account: Some(1),
        state: Some(crate::terminal::ProgramState::Working),
        ..TerminalStatus::default()
    };
    hosted.share(Some(status.clone()));
    let mut first = connect(&link);
    let sent = messages(&mut first);
    assert_eq!(sent[2]["status"]["account"], 1);
    assert_eq!(
        sent.iter()
            .map(|message| message["type"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["presence", "host", "status"]
    );
    assert_eq!(
        serde_json::from_value::<TerminalStatus>(sent[2]["status"].clone()).unwrap(),
        status
    );
    hosted.share(None);
    assert_eq!(messages(&mut first)[0]["status"], Value::Null);
    link.disconnected(1);
    let mut second = connect(&link);
    assert_eq!(messages(&mut second).len(), 2);
    link.disconnected(1);
    hosted.share(Some(status));
    assert_eq!(messages(&mut second).len(), 1, "the second one goes on");
}

#[tokio::test(start_paused = true)]
async fn dropping_a_pipe_on_another_thread_closes_it_after_queued_data() {
    let link = Arc::new(Link::default());
    let (control, _controls) = mpsc::unbounded_channel();
    let (frames, mut waiting) = mpsc::channel(1);
    link.connected(Outgoing {
        runtime: Handle::current(),
        control,
        frames,
    });
    let pipe = link.call("computer").await.unwrap();
    let id = pipe.id();
    pipe.send(&mut Some(vec![1])).await.unwrap();
    std::thread::spawn(move || drop(pipe)).join().unwrap();
    assert!(waiting.try_recv().unwrap().is_binary());
    let closed = tokio::time::timeout(SEND, waiting.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(closed, text(&json!({"type":"close","pipe":id})));
}

#[tokio::test]
async fn the_device_drops_a_trial_but_never_a_call_or_revocation_on_overflow() {
    let link = Arc::new(Link::default());
    let mut controls = connect(&link);
    let mut view = link.open(Uuid::now_v7(), Uuid::now_v7()).await.unwrap();
    let call = link.call("computer").await.unwrap();
    for pipe in [&view, &call] {
        let mut frame = pipe.id.as_bytes().to_vec();
        frame.resize(PIPE_ID + 64 * 1024, 0);
        for _ in 0..channel::INCOMING_BYTES / (64 * 1024) {
            link.frame(&frame);
        }
        frame[PIPE_ID] = 3;
        frame[PIPE_ID + 8] = 1;
        link.frame(&frame);
    }
    let closed: Vec<_> = messages(&mut controls)
        .into_iter()
        .filter(|notice| notice["type"] == "close")
        .collect();
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["pipe"], call.id.to_string());
    assert_eq!(view.receive().await.unwrap().unwrap()[0], 0);
    let mut next = view.id.as_bytes().to_vec();
    next.resize(PIPE_ID + 64 * 1024, 1);
    link.frame(&next);
    link.message(&json!({"type":"closed","pipe":view.id,"status":403}))
        .unwrap();
    for _ in 1..channel::INCOMING_BYTES / (64 * 1024) {
        assert_eq!(view.receive().await.unwrap().unwrap()[0], 0);
    }
    assert_eq!(view.receive().await.unwrap().unwrap()[0], 1);
    assert!(matches!(
        view.receive().await,
        Err(Error::Backend { status: 403, .. })
    ));
}

#[tokio::test]
async fn a_viewer_notice_without_its_person_opens_no_pipe_and_the_link_goes_on() {
    let link = Arc::new(Link::default());
    let session = Uuid::now_v7();
    let _controls = connect(&link);
    let notice = |user: Value| json!({"type":"viewer","pipe":Uuid::now_v7(),"sessionId":session,"userId":user,"deviceId":"phone"});
    let (read, refused) = std::sync::mpsc::channel();
    std::thread::spawn({
        let (link, notice) = (Arc::clone(&link), notice(json!(7)));
        move || read.send(link.message(&notice).is_err()).unwrap()
    });
    assert_eq!(refused.recv_timeout(Duration::from_secs(5)), Ok(true));
    assert!(link.shared.lock().unwrap().routes.is_empty());
    let mut hosted = link.host(session, Uuid::now_v7());
    assert!(link.message(&notice(json!("friend"))).unwrap().is_none());
    assert!(matches!(
        hosted.events.try_recv(),
        Ok(HostEvent::Viewer(visitor)) if visitor.user == "friend"
    ));
}
