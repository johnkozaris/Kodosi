use std::sync::atomic::AtomicU64;

use super::{
    super::channel::tests::{Pipe, pair, stand_in_snapshot},
    *,
};
use crate::{
    identity::keys::DeviceKeys,
    network::{
        CheckpointCut,
        fake_backend::{admits, client, listed, publication, serve},
    },
    terminal::Checkpoint,
};

struct Terminal {
    frames: broadcast::Sender<PublishedFrame>,
    sequence: Arc<AtomicU64>,
    input: mpsc::UnboundedReceiver<Vec<u8>>,
    files: mpsc::UnboundedReceiver<Bytes>,
    viewer: Channel<Pipe>,
    received: u64,
    heartbeat: u32,
    served: tokio::task::JoinHandle<Result<()>>,
}

impl Terminal {
    fn write(&self, bytes: &[u8]) {
        let sequence = self.sequence.fetch_add(1, Ordering::SeqCst);
        drop(self.frames.send(PublishedFrame::Raw {
            sequence,
            bytes: Bytes::copy_from_slice(bytes),
        }));
    }

    async fn next(&mut self) -> Frame {
        loop {
            let (frame, size) = tokio::time::timeout(Duration::from_secs(5), self.viewer.receive())
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            if frame.carries_output() {
                self.received += size as u64;
            }
            match frame {
                Frame::Heartbeat { number, .. } => self.heartbeat = number,
                frame => return frame,
            }
        }
    }

    async fn acknowledge(&mut self) {
        let received = self.received;
        self.viewer.send(&Frame::Ack { received }).await.unwrap();
    }

    async fn keyframe(&mut self) -> (u64, usize) {
        let mut size = 0;
        loop {
            match self.next().await {
                Frame::Keyframe {
                    next_sequence,
                    more,
                    part,
                } => {
                    size += part.len();
                    self.acknowledge().await;
                    if !more {
                        return (next_sequence, size);
                    }
                }
                other => panic!("expected a keyframe, got {other:?}"),
            }
        }
    }
}

const VISIBLE: usize = 300;

async fn two_devices() -> (Channel<Pipe>, Channel<Pipe>) {
    let device = || DeviceKeys::generate().unwrap();
    pair(&device(), &device()).await
}

fn stream(
    channel: Channel<Pipe>,
    output: broadcast::Receiver<PublishedFrame>,
    requests: &mpsc::Sender<HostRequest>,
    connection: Uuid,
    has_screen: bool,
) -> Stream<'_, Pipe> {
    let controller = Controller {
        connection,
        authorization: CancellationToken::new(),
    };
    let peer = watch::channel(None).1;
    let finder = Finder::relay();
    Stream::new(
        channel, output, requests, controller, finder, peer, has_screen,
    )
}

fn serve_view(
    channel: Channel<Pipe>,
    output: broadcast::Receiver<PublishedFrame>,
    requests: mpsc::Sender<HostRequest>,
    connection: Uuid,
    has_screen: bool,
) -> tokio::task::JoinHandle<Result<()>> {
    tokio::spawn(async move {
        let mut stream = stream(channel, output, &requests, connection, has_screen);
        let result = stream.serve().await;
        stream.channel.close().await;
        result
    })
}

async fn terminal(snapshot_bytes: usize) -> Terminal {
    let (viewer, channel) = two_devices().await;
    let (frames, output) = broadcast::channel(512);
    let (requests, mut received) = mpsc::channel(64);
    let sequence = Arc::new(AtomicU64::new(0));
    let (typed, input) = mpsc::unbounded_channel();
    let (pasted, files) = mpsc::unbounded_channel();
    let (barrier, current) = (frames.clone(), Arc::clone(&sequence));
    tokio::spawn(async move {
        let mut saved = std::collections::HashSet::new();
        while let Some(request) = received.recv().await {
            match request {
                HostRequest::Bootstrap {
                    request_id,
                    history,
                    reply,
                    ..
                } => {
                    let body = stand_in_snapshot(if history { snapshot_bytes } else { VISIBLE });
                    let checkpoint = Checkpoint::new(body, false).unwrap();
                    drop(barrier.send(PublishedFrame::BootstrapBarrier { request_id }));
                    drop(reply.send(Ok(CheckpointCut {
                        checkpoint,
                        next_sequence: current.load(Ordering::SeqCst),
                    })));
                }
                HostRequest::Control {
                    control: TerminalControl::Input { bytes },
                    reply,
                    ..
                } => {
                    drop(typed.send(bytes));
                    drop(reply.send(Ok(json!({"accepted":true}))));
                }
                HostRequest::Control { reply, .. } => {
                    drop(reply.send(Err(Text::plain("The terminal refused the size."))));
                }
                HostRequest::File {
                    file, to, reply, ..
                } => {
                    let answer = match (file, to) {
                        (HostFile::Known { digest, .. }, _) if !saved.contains(&digest) => {
                            json!({"missing": true})
                        }
                        (HostFile::Known { name, .. }, _) => json!({"key": name}),
                        (HostFile::Whole(file), FileUse::Paste) => {
                            saved.insert(file.digest);
                            drop(pasted.send(file.bytes));
                            json!({"key": file.name})
                        }
                        (HostFile::Whole(file), _) => {
                            drop(pasted.send(file.bytes));
                            json!({"key": format!("/work/{}", file.name)})
                        }
                    };
                    drop(reply.send(Ok(answer)));
                }
                _ => {}
            }
        }
    });
    let served = serve_view(channel, output, requests, Uuid::now_v7(), true);
    Terminal {
        frames,
        sequence,
        input,
        files,
        viewer,
        received: 0,
        heartbeat: 0,
        served,
    }
}

#[tokio::test(start_paused = true)]
async fn a_view_starts_with_the_current_screen_and_then_gets_output_in_order() {
    let mut terminal = terminal(100).await;
    let lines = (0..=256)
        .map(|i| format!("line {i}\r\n"))
        .collect::<Vec<_>>();
    terminal.write(lines[0].as_bytes());
    let (next_sequence, _) = terminal.keyframe().await;
    assert!(next_sequence <= 1);
    let mut expected = next_sequence;
    for line in &lines[1..] {
        terminal.write(line.as_bytes());
    }
    while expected < lines.len() as u64 {
        let Frame::Output {
            first_sequence,
            chunks,
        } = terminal.next().await
        else {
            panic!("output");
        };
        assert_eq!(first_sequence, expected);
        for chunk in chunks {
            assert_eq!(chunk, lines[expected as usize].as_bytes());
            expected += 1;
        }
        terminal.acknowledge().await;
    }
}

#[tokio::test]
async fn a_stalled_viewer_replaces_a_resize_backlog_with_an_ordered_snapshot() {
    let (requests, _commands) = mpsc::channel(4);
    let (_viewer, channel) = two_devices().await;
    let output = broadcast::channel(4).1;
    let mut stream = stream(channel, output, &requests, Uuid::now_v7(), true);
    stream.live = true;
    let resize = |at_sequence| {
        Ok(PublishedFrame::Resize {
            rows: 25,
            cols: 80,
            cell: Default::default(),
            at_sequence,
        })
    };
    stream.published(resize(0));
    stream.published(Ok(PublishedFrame::Raw {
        sequence: 0,
        bytes: Bytes::from_static(b"typing"),
    }));
    stream.published(resize(1));
    assert!(matches!(
        stream.next_frame(),
        Some(Frame::Resize { at_sequence: 0, .. })
    ));
    assert!(matches!(
        stream.next_frame(),
        Some(Frame::Output {
            first_sequence: 0,
            ..
        })
    ));
    assert!(matches!(
        stream.next_frame(),
        Some(Frame::Resize { at_sequence: 1, .. })
    ));
    for _ in 0..stream.window() / size_of::<Waiting>() + 2 {
        stream.published(resize(1));
    }
    assert!(stream.waiting.is_empty());
    assert!(stream.snapshot_at().is_some());
}

#[tokio::test(start_paused = true)]
async fn typing_reaches_the_terminal_while_a_snapshot_or_output_is_stuck_in_the_channel() {
    for checkpoint in [true, false] {
        let (mut viewer, channel) = two_devices().await;
        let writer = channel.writer();
        let (_frames, output) = broadcast::channel(4);
        let (requests, mut commands) = mpsc::channel(4);
        let mut stream = stream(channel, output, &requests, Uuid::now_v7(), true);
        let authorization = stream.controller.authorization.clone();
        stream.live = true;
        let block = Bytes::from(super::super::channel::tests::noise(if checkpoint {
            wire::KEYFRAME_PART
        } else {
            wire::RAW_CHUNK_LIMIT
        }));
        if checkpoint {
            stream.parts.push_back(block.clone());
        } else {
            stream.waiting_bytes = block.len();
            stream.waiting.push_back(Waiting::Output {
                sequence: 0,
                bytes: block.clone(),
            });
        }

        let held = writer
            .reserve_many(writer.capacity() - usize::from(!checkpoint))
            .await
            .unwrap();
        let mut serving = std::pin::pin!(stream.serve());
        assert!(futures_util::poll!(&mut serving).is_pending());
        assert_eq!(writer.capacity(), 0);
        for (offset, key) in [(0, b'x'), (1, 3)] {
            viewer
                .send(&Frame::Input {
                    offset,
                    heartbeat: 0,
                    bytes: Bytes::from(vec![key]),
                })
                .await
                .unwrap();
            assert!(futures_util::poll!(&mut serving).is_pending());
            let HostRequest::Control {
                control: TerminalControl::Input { bytes },
                reply,
                ..
            } = commands
                .try_recv()
                .expect("typing must not wait for the viewer to read")
            else {
                panic!("expected input");
            };
            assert_eq!(bytes, [key]);
            reply.send(Ok(json!({"accepted":true}))).unwrap();
        }
        drop(held);
        assert!(futures_util::poll!(&mut serving).is_pending());
        match viewer.receive().await.unwrap().unwrap().0 {
            Frame::Keyframe {
                part, more: false, ..
            } if checkpoint => assert_eq!(part, block),
            Frame::Output {
                first_sequence: 0,
                chunks,
            } if !checkpoint => assert_eq!(chunks, [block]),
            _ => panic!("lost the pending frame"),
        }
        for expected in 1..=2 {
            assert!(matches!(viewer.receive().await.unwrap().unwrap().0,
                Frame::InputAck { offset } if offset == expected));
        }
        authorization.cancel();
        serving.await.unwrap();
    }
}

#[tokio::test]
async fn input_is_confirmed_in_order_and_input_out_of_order_ends_the_channel() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    terminal.write(b"prompt");
    assert!(matches!(terminal.next().await, Frame::Output { .. }));
    let heartbeat = terminal.heartbeat;
    for (offset, bytes) in [(0, &b"ls"[..]), (2, b"\r")] {
        terminal
            .viewer
            .send(&Frame::Input {
                offset,
                heartbeat,
                bytes: Bytes::copy_from_slice(bytes),
            })
            .await
            .unwrap();
    }
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 2 }
    ));
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 3 }
    ));
    assert_eq!(terminal.input.recv().await.unwrap(), b"ls");
    assert_eq!(terminal.input.recv().await.unwrap(), b"\r");

    let request_id = Uuid::now_v7();
    terminal
        .viewer
        .send(&Frame::Control {
            request_id,
            control: TerminalControl::Interrupt,
        })
        .await
        .unwrap();
    let Frame::ControlResult(result) = terminal.next().await else {
        panic!("control result");
    };
    assert_eq!((result.request_id, result.accepted), (request_id, false));

    terminal
        .viewer
        .send(&Frame::Input {
            offset: 9,
            heartbeat,
            bytes: Bytes::from_static(b"x"),
        })
        .await
        .unwrap();
    assert!(terminal.served.await.unwrap().is_err());
    assert!(terminal.input.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn input_that_is_more_than_two_heartbeats_old_ends_the_channel_and_is_not_typed() {
    let mut terminal = terminal(400_000).await;
    terminal.keyframe().await;
    while terminal.heartbeat < 4 {
        let (frame, size) = terminal.viewer.receive().await.unwrap().unwrap();
        if frame.carries_output() {
            terminal.received += size as u64;
        }
        if let Frame::Heartbeat { number, .. } = frame {
            terminal.heartbeat = number;
        }
        terminal.acknowledge().await;
    }
    terminal
        .viewer
        .send(&Frame::Input {
            offset: 0,
            heartbeat: terminal.heartbeat - LATE_HEARTBEATS,
            bytes: Bytes::from_static(b"a"),
        })
        .await
        .unwrap();
    assert!(matches!(
        terminal.next().await,
        Frame::InputAck { offset: 1 }
    ));
    assert_eq!(terminal.input.recv().await.unwrap(), b"a");

    terminal
        .viewer
        .send(&Frame::Input {
            offset: 1,
            heartbeat: terminal.heartbeat - LATE_HEARTBEATS - 1,
            bytes: Bytes::from_static(b"b"),
        })
        .await
        .unwrap();
    assert!(terminal.served.await.unwrap().is_err());
    assert!(terminal.input.try_recv().is_err());
}

impl Terminal {
    async fn arrival(&mut self) -> FileArrival {
        loop {
            match self.next().await {
                Frame::FileArrival(arrival) => return arrival,
                Frame::Keyframe { .. } | Frame::Output { .. } => self.acknowledge().await,
                _ => {}
            }
        }
    }

    async fn offer(&mut self, file: &SentFile, sha256: String, to: FileUse) -> FileArrival {
        let id = Uuid::now_v7();
        self.viewer
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256,
                name: file.name.clone(),
                to,
            }))
            .await
            .unwrap();
        let arrival = self.arrival().await;
        assert_eq!(arrival.id, id);
        arrival
    }

    async fn send_parts(&mut self, id: Uuid, bytes: &[u8]) -> FileArrival {
        let mut offset = 0;
        for part in bytes.chunks(wire::FILE_PART) {
            self.viewer
                .send(&Frame::FilePart {
                    id,
                    offset,
                    bytes: Bytes::copy_from_slice(part),
                })
                .await
                .unwrap();
            offset += part.len() as u64;
            let arrival = self.arrival().await;
            assert_eq!(
                (arrival.step, arrival.received),
                (FileStep::Receiving, offset)
            );
        }
        self.arrival().await
    }
}

fn file(name: &str, fill: u8) -> SentFile {
    SentFile::new(
        Bytes::from(vec![fill; 2 * wire::FILE_PART + 99]),
        name.to_owned(),
    )
    .unwrap()
}

#[tokio::test]
async fn a_file_returns_its_stored_name_after_all_parts_arrive_and_on_reuse() {
    let mut terminal = terminal(100).await;
    terminal.keyframe().await;
    let first = file("notes.txt", 1);
    assert_eq!(
        terminal
            .offer(&first, first.sha256(), FileUse::Dosi)
            .await
            .step,
        FileStep::Refused
    );
    let asked = terminal.offer(&first, first.sha256(), FileUse::Paste).await;
    assert_eq!((asked.step, asked.received), (FileStep::Receiving, 0));
    let done = terminal.send_parts(asked.id, &first.bytes).await;
    assert_eq!(
        (done.step, done.key.as_deref()),
        (FileStep::Done, Some("notes.txt"))
    );
    assert_eq!(terminal.files.recv().await.unwrap(), first.bytes);

    let again = terminal.offer(&first, first.sha256(), FileUse::Paste).await;
    assert_eq!((again.step, again.key), (FileStep::Done, done.key));
    assert!(terminal.files.try_recv().is_err());

    let damaged = file("notes.txt", 2);
    let asked = terminal
        .offer(&damaged, file("notes.txt", 3).sha256(), FileUse::Paste)
        .await;
    assert_eq!(asked.step, FileStep::Receiving);
    let refused = terminal.send_parts(asked.id, &damaged.bytes).await;
    assert_eq!(
        (
            refused.step,
            refused.message.map(|message| message.to_string())
        ),
        (
            FileStep::Refused,
            Some(text!("The file arrived damaged. Send it again.").to_string())
        )
    );
    assert!(terminal.files.try_recv().is_err());
}

async fn server(answer: impl Fn(&str) -> (u16, Value) + Send + 'static) -> String {
    serve(move |request| admits(&request.line).unwrap_or_else(|| answer(&request.line))).await
}

fn owner_on_a_laptop(
    address: &str,
    known: &[&crate::identity::pins::IdentityBundle],
) -> (
    tempfile::TempDir,
    BackendClient,
    Credentials,
    DeviceKeys,
    String,
) {
    let (root, network) = client(address);
    let (laptop, bundle) = crate::projects::crypto_tests::person();
    let owner = bundle.user_id.clone();
    network.assume_identity(crate::network::Identity {
        user_id: owner.clone(),
        device_id: laptop.device_id.clone(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    let credentials = network.credentials().unwrap();
    for bundle in std::iter::once(&bundle).chain(known.iter().copied()) {
        let identity =
            crate::identity::pins::Pins::without_time(bundle, &bundle.root().unwrap()).unwrap();
        network.keep_identity(&credentials, &bundle.user_id, &identity, "kept".to_owned());
    }
    (root, network, credentials, laptop, owner)
}

async fn asks_to_close(publication: &Publication, user: &str, device: &str, signer: &DeviceKeys) {
    use crate::network::{crypto, wire::CloseRequest};
    use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
    let dto = &mut publication.sharing.write().await.reported;
    let preimage = crypto::terminal_close_preimage(
        &dto.owner_user_id,
        dto.id,
        dto.incarnation_id,
        user,
        device,
    )
    .unwrap();
    dto.close_request = Some(CloseRequest {
        user_id: user.to_owned(),
        device_id: device.to_owned(),
        signature: BASE64.encode(crypto::sign(signer.signing_key(), &preimage).unwrap()),
    });
}

#[tokio::test]
async fn a_delayed_device_check_cannot_replace_a_viewer_or_use_a_revoked_grant() {
    let (_root, network, credentials, laptop, owner) = owner_on_a_laptop("http://127.0.0.1:9", &[]);
    let (session, _host) = publication(
        &listed(&owner, &laptop.device_id, None, &["friend"]),
        &["friend"],
    );
    let checked = async || {
        access(&network, &session, &credentials, "friend")
            .await
            .unwrap()
    };
    let viewers = Viewers::default();
    let seat = |channel| Seat {
        viewers: Arc::clone(&viewers),
        channel,
        joined: false,
    };
    let viewer = || Admitted {
        user: "friend".into(),
        device: "phone".into(),
        key: vec![],
        cancel: CancellationToken::new(),
    };
    let mut first = seat(Uuid::now_v7());
    first
        .join(&session, &credentials, checked().await, viewer())
        .await
        .unwrap();
    let mut duplicate = seat(first.channel);
    assert!(
        duplicate
            .join(&session, &credentials, checked().await, viewer())
            .await
            .is_err()
    );
    assert!(!duplicate.leave());
    let last = checked().await;
    for _ in 1..VIEWERS {
        seat(Uuid::now_v7())
            .join(&session, &credentials, checked().await, viewer())
            .await
            .unwrap();
    }
    let mut late = seat(Uuid::now_v7());
    assert!(
        late.join(&session, &credentials, last, viewer())
            .await
            .is_err()
    );
    assert!(first.leave());
    let before = checked().await;
    session.sharing.write().await.local.shared_with.clear();
    assert!(
        late.join(&session, &credentials, before, viewer())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn only_a_device_with_the_key_that_the_identity_of_its_person_names_enters_a_terminal() {
    let address = server(|_| (304, Value::Null)).await;
    let (_root, network, credentials, laptop, owner) = owner_on_a_laptop(&address, &[]);
    let (publication, _host) = publication(&listed(&owner, &laptop.device_id, None, &[]), &[]);
    let enters = async |device: &str, key: &[u8]| {
        admit(&network, &publication, &credentials, (&owner, device), key)
            .await
            .map(drop)
            .map_err(|refused| refused.code)
    };

    assert_eq!(
        enters(&laptop.device_id, laptop.signing_public()).await,
        Ok(())
    );
    let stranger = DeviceKeys::generate().unwrap();
    assert_eq!(
        enters(&laptop.device_id, stranger.signing_public()).await,
        Err("access".to_owned()),
        "a device that shows another key than its certificate is refused"
    );
    assert_eq!(
        enters(&stranger.device_id, laptop.signing_public()).await,
        Err("access".to_owned()),
        "a device that the identity does not list is refused"
    );
    let gone = Credentials {
        cancel: CancellationToken::new(),
        ..credentials.clone()
    };
    gone.cancel.cancel();
    let device = (stranger.device_id.as_str(), stranger.signing_public());
    let refused = admit(&network, &publication, &gone, (&owner, device.0), device.1).await;
    assert_eq!(
        refused.unwrap_err().code,
        "busy",
        "a device that the host cannot check now is asked to try again"
    );
}

#[tokio::test]
async fn the_host_serves_a_terminal_only_while_the_server_names_this_computer_this_owner_and_this_run()
 {
    let said = Arc::new(std::sync::Mutex::new(Value::Null));
    let given = Arc::clone(&said);
    let address = server(move |_| (200, given.lock().unwrap().clone())).await;
    let (_root, network, credentials, laptop, owner) = owner_on_a_laptop(&address, &[]);
    let terminal = listed(&owner, &laptop.device_id, None, &[]);
    let (publication, _host) = publication(&terminal, &[]);

    *said.lock().unwrap() = terminal.clone();
    current_publication(&network, &publication, &credentials)
        .await
        .unwrap();
    for (field, another) in [
        ("incarnationId", json!(Uuid::now_v7())),
        ("hostDeviceId", json!("another computer")),
        ("ownerUserId", json!("another person")),
    ] {
        let mut changed = terminal.clone();
        changed[field] = another;
        *said.lock().unwrap() = changed;
        assert!(
            matches!(
                current_publication(&network, &publication, &credentials).await,
                Err(Error::Stale)
            ),
            "{field}"
        );
    }
}

#[tokio::test]
async fn the_review_cuts_each_view_that_lost_its_access_and_keeps_the_views_while_no_answer_comes()
{
    let (_, another_account) = crate::projects::crypto_tests::person();
    let answers = Arc::new(std::sync::Mutex::new([
        (200, Value::Null),
        (304, Value::Null),
    ]));
    let given = Arc::clone(&answers);
    let address = server(move |request| {
        let terminal = request.starts_with("GET /api/sessions/");
        given.lock().unwrap()[usize::from(!terminal)].clone()
    })
    .await;
    let (_root, network, credentials, laptop, owner) = owner_on_a_laptop(&address, &[]);
    let terminal = listed(&owner, &laptop.device_id, None, &["friend"]);
    let answer = |terminal: (u16, Value), identity: (u16, Value)| {
        *answers.lock().unwrap() = [terminal, identity];
    };
    let (publication, _host) = publication(&terminal, &[]);
    let viewers = Viewers::default();
    let view = |user: &str, device: &str, key: &[u8]| {
        let cancel = CancellationToken::new();
        viewers.lock().unwrap().insert(
            Uuid::now_v7(),
            Admitted {
                user: user.to_owned(),
                device: device.to_owned(),
                key: key.to_vec(),
                cancel: cancel.clone(),
            },
        );
        cancel
    };
    let stranger = DeviceKeys::generate().unwrap();
    let own = view(&owner, &laptop.device_id, laptop.signing_public());
    let another_key = view(&owner, &laptop.device_id, stranger.signing_public());
    let removed_device = view(&owner, &stranger.device_id, stranger.signing_public());
    let not_chosen = view("friend", "phone", &[1; 32]);

    answer((200, terminal.clone()), (304, Value::Null));
    review(&network, &publication, &credentials, &viewers)
        .await
        .unwrap();
    assert!(!own.is_cancelled());
    assert!(
        another_key.is_cancelled(),
        "a view whose device now has another key ends"
    );
    assert!(
        removed_device.is_cancelled(),
        "a view of a device that left the identity ends"
    );
    assert!(
        not_chosen.is_cancelled(),
        "a view of a person whom only the server lists ends"
    );

    for silent in [
        ((503, Value::Null), (304, Value::Null)),
        ((200, terminal.clone()), (503, Value::Null)),
    ] {
        answer(silent.0, silent.1);
        review(&network, &publication, &credentials, &viewers)
            .await
            .unwrap();
        assert!(
            !own.is_cancelled(),
            "a check that got no answer ends no view"
        );
    }

    answer(
        (200, terminal.clone()),
        (200, serde_json::to_value(&another_account).unwrap()),
    );
    review(&network, &publication, &credentials, &viewers)
        .await
        .unwrap();
    assert!(
        own.is_cancelled(),
        "a view ends when the server gives an identity that does not hold"
    );

    answer((404, Value::Null), (304, Value::Null));
    assert!(
        review(&network, &publication, &credentials, &viewers)
            .await
            .is_err(),
        "a terminal that the server refuses ends the review"
    );
}

#[tokio::test]
async fn a_terminal_closes_only_on_a_request_that_a_device_of_a_person_with_access_signed() {
    let (phone, outsider) = crate::projects::crypto_tests::person();
    let friend_identity = Arc::new(std::sync::Mutex::new(503));
    let removed = Arc::new(AtomicU64::new(0));
    let (status, deleted) = (Arc::clone(&friend_identity), Arc::clone(&removed));
    let address = server(move |request| {
        if request.starts_with("DELETE /api/sessions/") && request.contains("/close-request?") {
            deleted.fetch_add(1, Ordering::Relaxed);
            return (200, json!({}));
        }
        (*status.lock().unwrap(), Value::Null)
    })
    .await;
    let (_root, network, credentials, laptop, owner) = owner_on_a_laptop(&address, &[&outsider]);
    let (publication, mut host) = publication(
        &listed(&owner, &laptop.device_id, None, &["friend"]),
        &["friend"],
    );
    let asked = async |user: &str, device: &str, signer: &DeviceKeys| {
        asks_to_close(&publication, user, device, signer).await;
        close_when_asked(&network, &publication, &credentials)
            .await
            .unwrap();
    };

    asked("friend", "phone", &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        0,
        "a request stays while the identity of its person got no answer"
    );
    *friend_identity.lock().unwrap() = 304;
    asked("friend", "phone", &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        1,
        "a request of a person whose identity the host cannot have is removed"
    );
    asked(&outsider.user_id, &phone.device_id, &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        2,
        "a request of a person without access is removed, although their own device signed it"
    );
    asked(&owner, &laptop.device_id, &phone).await;
    assert_eq!(
        removed.load(Ordering::Relaxed),
        3,
        "a request that another key signed than the key of its device is removed"
    );
    assert!(host.try_recv().is_err());

    asked(&owner, &laptop.device_id, &laptop).await;
    assert!(matches!(
        host.try_recv(),
        Ok(HostRequest::Control {
            control: TerminalControl::Close,
            ..
        })
    ));
    assert_eq!(removed.load(Ordering::Relaxed), 3);
}

#[tokio::test]
async fn a_person_enters_only_by_the_choice_of_the_owner_and_never_by_the_list_of_the_server() {
    let (_root, network) = client("http://127.0.0.1:9");
    network.assume_identity(crate::network::Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: true,
    });
    network.sign_friends(&["friend"]).await;
    let credentials = network.credentials().unwrap();
    let project = Uuid::now_v7();
    for (published_project, chosen_project, same_project) in [
        (None, None, false),
        (None, Some(project), false),
        (Some(project), None, false),
        (Some(project), Some(Uuid::now_v7()), false),
        (Some(project), Some(project), true),
    ] {
        for people in [&[][..], &["friend", "listed"][..]] {
            for chosen in [&[][..], &["friend"][..]] {
                let (session, _host) = publication(
                    &listed("owner", "laptop", published_project, people),
                    chosen,
                );
                session.sharing.write().await.local.project_id = chosen_project;
                let may_enter =
                    people.contains(&"friend") && (chosen.contains(&"friend") || same_project);
                assert_eq!(
                    access(&network, &session, &credentials, "friend")
                        .await
                        .is_some(),
                    may_enter
                );
                assert!(
                    access(&network, &session, &credentials, "listed")
                        .await
                        .is_none()
                );
                session.sharing.write().await.local.dosi = true;
                assert!(
                    access(&network, &session, &credentials, "friend")
                        .await
                        .is_none()
                );
                assert!(
                    access(&network, &session, &credentials, "owner")
                        .await
                        .is_some()
                );
            }
        }
    }
}

#[tokio::test]
async fn an_unapproved_host_refuses_to_publish_without_calling_the_server() {
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let address = server(move |_| {
        counted.fetch_add(1, Ordering::Relaxed);
        (403, json!({"error": "This device is not approved."}))
    })
    .await;
    let (_root, network) = client(&address);
    network.assume_identity(crate::network::Identity {
        user_id: "owner".into(),
        device_id: "laptop".into(),
        display_name: "Owner".into(),
        enrolled: false,
    });
    let generation = network.generation();
    for project in [None, Some(Uuid::now_v7())] {
        for members in [&[][..], &["friend"][..]] {
            let (session, _host) =
                publication(&listed("owner", "laptop", project, members), members);
            let session = Arc::new(session);
            let mut output = session.output.lock().await.take().unwrap();
            for _ in 0..3 {
                let result = run(&network, &session, &mut output, generation).await;
                assert!(matches!(result, Err(Error::EnrollmentRequired)));
            }
        }
    }
    assert_eq!(calls.load(Ordering::Relaxed), 0);
}

struct CanvasView {
    viewer: Channel<Pipe>,
    _place: crate::canvas::Place,
    _folder: tempfile::TempDir,
    _changes: mpsc::Receiver<crate::terminal::SessionChange>,
}

impl CanvasView {
    async fn next(&mut self) -> Frame {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.viewer.receive())
                .await
                .unwrap()
                .unwrap()
                .unwrap()
                .0;
            if !matches!(frame, Frame::Heartbeat { .. }) {
                return frame;
            }
        }
    }
}

const CANVAS_OWNER: &str = "01992e43-53db-7040-8e02-f6ebf4149b28";

async fn canvas_view(user: &str) -> CanvasView {
    let (viewer, channel) = two_devices().await;
    let folder = tempfile::tempdir().unwrap();
    let services = crate::canvas::CanvasServices::new(folder.path(), true, watch::channel(None).1);
    let id = Uuid::now_v7();
    let canvas = crate::canvas::CanvasHandle::spawn(id, folder.path(), services);
    let (told, _changes) = mpsc::channel(8);
    let place = crate::canvas::Place::open(
        id,
        kodosi_os::fs::canonicalize(folder.path()).unwrap(),
        canvas,
        told,
    );
    let (requests, output) = (place.host_requests.clone(), place.output());
    let connection = Uuid::now_v7();
    requests
        .send(HostRequest::ResetPresence {
            owner: Some(CANVAS_OWNER.to_owned()),
        })
        .await
        .unwrap();
    requests
        .send(HostRequest::Connected {
            connection_id: connection,
            user_id: user.to_owned(),
            device_id: Uuid::now_v7().to_string(),
            lifetime: CancellationToken::new(),
        })
        .await
        .unwrap();
    drop(serve_view(channel, output, requests, connection, false));
    CanvasView {
        viewer,
        _place: place,
        _folder: folder,
        _changes,
    }
}

#[tokio::test]
async fn only_the_owner_can_stage_an_attachment_on_dosis_channel() {
    let file = SentFile::new(
        Bytes::from_static(b"the actual shared file"),
        "agenda.txt".into(),
    )
    .unwrap();
    for (user, accepted) in [(CANVAS_OWNER, true), ("another person", false)] {
        let mut view = canvas_view(user).await;
        let id = Uuid::now_v7();
        view.viewer
            .send(&Frame::File(FileOffer {
                id,
                size: file.bytes.len() as u64,
                sha256: file.sha256(),
                name: file.name.clone(),
                to: FileUse::Dosi,
            }))
            .await
            .unwrap();
        while !matches!(
            view.next().await,
            Frame::FileArrival(FileArrival {
                step: FileStep::Receiving,
                ..
            })
        ) {}
        view.viewer
            .send(&Frame::FilePart {
                id,
                offset: 0,
                bytes: file.bytes.clone(),
            })
            .await
            .unwrap();
        let arrival = loop {
            if let Frame::FileArrival(answer) = view.next().await
                && answer.step != FileStep::Receiving
            {
                break answer;
            }
        };
        let path = view
            ._folder
            .path()
            .join("attachments")
            .join(CANVAS_OWNER)
            .join(file.sha256())
            .join(&file.name);
        if accepted {
            assert_eq!(arrival.step, FileStep::Done, "{:?}", arrival.message);
            assert_eq!(arrival.key.as_deref(), Some(file.sha256().as_str()));
            assert_eq!(std::fs::read(path).unwrap(), file.bytes);
        } else {
            assert_eq!(arrival.step, FileStep::Refused);
            assert!(!path.exists());
        }
    }
}

async fn answer_pipe(
    requests: &mut mpsc::Receiver<HostRequest>,
) -> (mpsc::Receiver<Vec<u8>>, mpsc::Sender<Vec<u8>>) {
    let HostRequest::Document { reply, .. } = requests.recv().await.unwrap() else {
        panic!("open canvas")
    };
    let (sender, commands) = mpsc::channel(4);
    let (frames, receiver) = mpsc::channel(4);
    reply
        .send(Ok(crate::canvas::PipeEnds { sender, receiver }))
        .unwrap();
    (commands, frames)
}

#[tokio::test(start_paused = true)]
async fn a_pipe_that_closes_or_opens_again_loses_no_accepted_edit_and_no_last_reply() {
    let (requests, mut commands) = mpsc::channel(4);
    let (_viewer, channel) = two_devices().await;
    let output = broadcast::channel(4).1;
    let mut stream = stream(channel, output, &requests, Uuid::now_v7(), false);
    let pipe = Uuid::now_v7();
    let open = || Frame::PipeOpen {
        pipe,
        key: "document".into(),
        name: "Ada".into(),
    };
    stream.received(open()).await.unwrap();
    let edit = Bytes::from_static(b"last edit");
    stream.pipes.accept(pipe, false, edit).unwrap();
    stream.received(Frame::PipeClose { pipe }).await.unwrap();
    let (mut edits, frames) = answer_pipe(&mut commands).await;
    assert_eq!(edits.recv().await.unwrap(), b"last edit");
    assert!(edits.recv().await.is_none());
    frames.closed().await;

    stream.received(open()).await.unwrap();
    let (_, old) = answer_pipe(&mut commands).await;
    old.send(b"stale".to_vec()).await.unwrap();
    stream.pipes.read().await;
    stream.received(open()).await.unwrap();
    let (_, current) = answer_pipe(&mut commands).await;
    old.closed().await;
    current.send(b"saved".to_vec()).await.unwrap();
    drop(current);
    stream.pipes.read().await;
    assert!(
        matches!(stream.pipes.take(), Some(Frame::PipeData { pipe: id, more: false, part }) if id == pipe && part == b"saved"[..])
    );
    stream.pipes.read().await;
    assert!(matches!(stream.pipes.take(), Some(Frame::PipeClose { pipe: id }) if id == pipe));
    assert!(stream.pipes.take().is_none());
}
