use super::*;

async fn watched(runtime: &mut Runtime, document: &OpenDocument) -> crate::video::VideoWatch {
    let (reply, watch) = oneshot::channel();
    runtime.watch_video(document.pipe, reply);
    watch.await.unwrap().unwrap()
}

fn picture(id: u32, kind: stream::FrameKind) -> Vec<u8> {
    stream::viewer::Frame {
        id,
        codec: stream::Codec::H264,
        detail: None,
        kind,
        region: None,
        data: Bytes::from_static(&[0, 0, 0, 1, 0x65]),
    }
    .encode()
    .to_vec()
}

async fn said(requests: &mut mpsc::Receiver<crate::network::TestRemoteRequest>) -> Value {
    let part = timeout(Duration::from_secs(5), pipe_part(requests))
        .await
        .expect("the viewer never sent the expected receipt or request");
    serde_json::from_slice(&part[1..]).unwrap()
}

fn acknowledged(id: u32) -> Value {
    serde_json::json!({ "type": "ack", "frame": id })
}

#[tokio::test(start_paused = true)]
async fn a_full_display_does_not_block_replacing_the_viewer_or_closing_the_stream() {
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let state = Bytes::from_static(b"\0{\"tabs\":[]}");
    let fill = async |display: &crate::video::VideoWatch| {
        for _ in 0..=crate::video::SHOWN_QUEUE {
            frames.send(state.to_vec()).await.unwrap();
        }
        // The carrier took every frame, but the display has no slot for the last.
        drop(frames.reserve_many(frames.max_capacity()).await.unwrap());
        assert_eq!(display.shown.capacity(), 0);
    };
    timeout(Duration::from_secs(5), fill(&watch)).await.unwrap();
    let mut replacement = watched(&mut runtime, &video).await;
    timeout(Duration::from_secs(5), async {
        watch.took.closed().await;
        assert_eq!(
            replacement.shown.recv().await,
            Some(crate::video::Shown::Message(state.clone()))
        );
    })
    .await
    .expect("stalled display kept the replacement from watching");
    timeout(Duration::from_secs(5), fill(&replacement))
        .await
        .unwrap();
    runtime
        .close_document(&Command::DocumentClose {
            request_id: Uuid::now_v7().to_string(),
            pipe: video.pipe.to_string(),
        })
        .unwrap();
    timeout(Duration::from_secs(5), frames.closed())
        .await
        .expect("a closed pipe retained the stream");
    assert!(replacement.took.is_closed());
}

#[tokio::test(start_paused = true)]
async fn a_viewer_after_unwatch_cannot_decode_against_the_previous_picture() {
    use crate::video::{Shown, Took};
    use stream::FrameKind::{Delta, Key};
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    timeout(Duration::from_secs(5), async {
        frames.send(picture(1, Key)).await.unwrap();
        assert_eq!(
            watch.shown.recv().await,
            Some(Shown::Frame(picture(1, Key).into()))
        );
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(1));
        drop(watch.took);
        assert_eq!(watch.shown.recv().await, None);

        let mut next = watched(&mut runtime, &video).await;
        frames.send(picture(2, Delta)).await.unwrap();
        assert_eq!(said(&mut requests).await, json!({"type":"keyframe"}));
        assert_eq!(said(&mut requests).await, acknowledged(2));
        frames.send(picture(3, Key)).await.unwrap();
        assert_eq!(
            next.shown.recv().await,
            Some(Shown::Frame(picture(3, Key).into()))
        );
    })
    .await
    .expect("a new decoder waited on the previous viewer");
}

#[tokio::test(start_paused = true)]
async fn a_watched_video_acknowledges_each_frame_in_order_and_one_that_the_app_has_once_it_took_it()
{
    use crate::video::{Shown, Took};
    use base64::Engine as _;
    use stream::FrameKind::{Anchor, Delta, Key};
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let mut video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    assert_eq!(heard(&mut video).await.event.kind(), "document.opened");
    let state = b"\0{\"tabs\":[]}".to_vec();
    let sound = stream::sound::Packet {
        stream: 13,
        number: 2,
        opus: bytes::Bytes::from_static(&[0xf4, 0xff, 0xfe]),
    }
    .for_listener(13);
    for message in [
        picture(1, Key),
        sound.to_vec(),
        picture(2, Delta),
        picture(4, Delta),
        state.clone(),
        picture(5, Anchor),
    ] {
        frames.send(message).await.unwrap();
    }
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(1, Key).into()))
    );
    assert_eq!(watch.shown.recv().await, Some(Shown::Sound(sound)));
    // The sound follows the frame. A marker on the same outbound pipe must
    // reach the host before any acknowledgement for the still-held frame.
    let marker = json!({"type":"marker"});
    runtime
        .send_to_document(&Command::DocumentSend {
            request_id: Uuid::now_v7().to_string(),
            pipe: video.pipe.to_string(),
            more: false,
            data: base64::engine::general_purpose::STANDARD.encode(stream::viewer::json(&marker)),
        })
        .unwrap();
    assert_eq!(said(&mut requests).await, marker);
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(said(&mut requests).await, acknowledged(1));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(2, Delta).into()))
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(watch.shown.recv().await, Some(Shown::Message(state.into())));
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(picture(5, Anchor).into())),
        "after the gap the anchor goes on, and the delta that the decoder cannot take does not"
    );
    watch.took.send(Took::Failed).await.unwrap();
    let mut told = Vec::new();
    for _ in 0..4 {
        told.push(said(&mut requests).await);
    }
    assert_eq!(
        told,
        [
            acknowledged(2),
            acknowledged(4),
            acknowledged(5),
            serde_json::json!({ "type": "keyframe" })
        ],
        "a decoder that cannot go on asks for a keyframe at once"
    );
    drop(frames);
}

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn corrections_wait_for_their_video_and_survive_a_busy_display() {
    use crate::video::{Shown, Took};
    use image::ImageEncoder as _;
    use stream::{FrameKind, detail::Update, viewer::Frame};

    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let size = [256, 16];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[255, 24, 160].repeat(256),
            16,
            16,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    let tile = |stamp, x| Update::tile(stamp, size, [x, 0, 16, 16], &png).unwrap();
    let early = tile(81, 0);
    frames.send(early.bytes().to_vec()).await.unwrap();
    assert_eq!(
        said(&mut requests).await,
        json!({"type":"detail","tile":[81,0]})
    );
    for (id, kind, changes) in [
        (1, FrameKind::Key, Update::reset(80, size)),
        (
            2,
            FrameKind::Delta,
            Update::clear(81, size, &[[0, 0, 16, 16]]),
        ),
    ] {
        let mut frame = Frame::decode(&picture(id, kind).into()).unwrap();
        frame.detail = Some(changes);
        let data = frame.encode();
        frames.send(data.to_vec()).await.unwrap();
        assert_eq!(watch.shown.recv().await, Some(Shown::Frame(data)));
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(id));
    }

    let burst: Vec<_> = (1..=8).map(|i| tile(81, i * 16)).collect();
    for patch in &burst {
        frames.send(patch.bytes().to_vec()).await.unwrap();
        assert_eq!(
            said(&mut requests).await,
            json!({"type":"detail","tile":patch.receipt().unwrap()})
        );
    }
    for patch in std::iter::once(&early).chain(&burst) {
        assert_eq!(
            watch.shown.recv().await,
            Some(Shown::Detail(patch.bytes().clone()))
        );
    }

    for i in 0..=8 {
        let patch = tile(82, i * 16);
        frames.send(patch.bytes().to_vec()).await.unwrap();
        if i < 8 {
            assert_eq!(
                said(&mut requests).await["tile"],
                json!(patch.receipt().unwrap())
            );
        }
    }
    let mut repair = Frame::decode(&picture(3, FrameKind::Key).into()).unwrap();
    repair.detail = Some(Update::reset(83, size));
    frames.send(repair.encode().to_vec()).await.unwrap();
    assert_eq!(
        watch.shown.recv().await,
        Some(Shown::Frame(repair.encode()))
    );
    watch.took.send(Took::Taken).await.unwrap();
    assert_eq!(said(&mut requests).await, acknowledged(3));
    assert_eq!(
        said(&mut requests).await["tile"],
        json!(tile(82, 128).receipt().unwrap())
    );
    assert!(watch.shown.try_recv().is_err());
}

#[cfg(feature = "host")]
#[tokio::test(start_paused = true)]
async fn video_receipts_release_obsolete_tiles_without_repainting_a_newer_edit() {
    use crate::video::{Shown, Took};
    use image::ImageEncoder as _;
    use stream::{FrameKind, detail::Update, viewer::Frame};

    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    let size = [48, 32];
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&[255, 24, 160], 1, 1, image::ExtendedColorType::Rgb8)
        .unwrap();
    let tile = Update::tile(80, size, [0, 0, 1, 1], &png).unwrap();
    let receipt = serde_json::json!({"type": "detail", "tile": [80, 0]});
    for (id, kind, changes) in [
        (1, FrameKind::Key, Update::reset(80, size)),
        (
            2,
            FrameKind::Delta,
            Update::clear(81, size, &[[0, 0, 16, 16]]),
        ),
    ] {
        let mut frame = Frame::decode(&picture(id, kind).into()).unwrap();
        frame.detail = Some(changes);
        let data = frame.encode();
        frames.send(data.to_vec()).await.unwrap();
        frames.send(tile.bytes().to_vec()).await.unwrap();
        assert_eq!(watch.shown.recv().await, Some(Shown::Frame(data)));
        watch.took.send(Took::Taken).await.unwrap();
        assert_eq!(said(&mut requests).await, acknowledged(id));
        assert_eq!(said(&mut requests).await, receipt);
        if id == 1 {
            assert_eq!(
                watch.shown.recv().await,
                Some(Shown::Detail(tile.bytes().clone()))
            );
        }
    }
    let barrier = stream::viewer::json(&serde_json::json!({"tabs":[]}));
    frames.send(barrier.to_vec()).await.unwrap();
    assert_eq!(watch.shown.recv().await, Some(Shown::Message(barrier)));
}

#[tokio::test(start_paused = true)]
async fn a_video_keeps_each_acknowledgement_while_the_way_to_the_stream_is_full() {
    let (mut runtime, _root) = registry_fixture();
    let remote = remote_session(Uuid::now_v7(), Uuid::now_v7());
    let (_view, mut requests, _updates) = open_view(&mut runtime, &remote).await;
    let video = open_pipe(&mut runtime, remote.id, "browser");
    let mut watch = watched(&mut runtime, &video).await;
    attempt_finished(&mut runtime).await;
    let frames = pipe_opened(&mut requests).await;
    // Saturate both queues and the one request that the carrier can hold
    // between them. The viewer must save the remaining ACKs until we drain.
    let count = u32::try_from(requests.max_capacity() + crate::canvas::PIPE_QUEUE + 4).unwrap();
    timeout(Duration::from_secs(5), async {
        for id in 1..=count {
            frames
                .send(picture(id, stream::FrameKind::Delta))
                .await
                .unwrap();
        }
        // This FIFO marker reaches the display only after all the deltas.
        // No ACK has been drained, so the two bounded queues cannot hold them all.
        let barrier = stream::viewer::json(&json!({"tabs": []}));
        frames.send(barrier.to_vec()).await.unwrap();
        assert_eq!(
            watch.shown.recv().await,
            Some(crate::video::Shown::Message(barrier))
        );
        for id in 1..=count {
            assert_eq!(said(&mut requests).await, acknowledged(id));
        }
    })
    .await
    .expect("the host did not receive every queued ACK");
}
