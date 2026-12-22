use bytes::Bytes;
use stream::{
    Decoder, Encoded, FrameKind,
    viewer::{self, Frame, Input, KeyAction, MouseAction, MouseButton},
};
use tokio::io::{AsyncWriteExt as _, DuplexStream};

use super::*;
use crate::{
    link::{Display, Message, Window},
    wire::Update,
};

const HEVC: Decoder = Decoder {
    codec: Codec::Hevc,
    hardware: true,
    detail: false,
};

struct Computer {
    helper: DuplexStream,
    events: mpsc::Sender<Event>,
    owner: watch::Sender<Option<String>>,
    viewers: Vec<Arc<Mailbox>>,
    seated: bool,
}

impl Computer {
    async fn start() -> Self {
        Self::serving(None).await
    }

    async fn serving(owner: Option<&str>) -> Self {
        Self::with(
            owner,
            Access {
                screen: true,
                input: true,
            },
        )
        .await
    }

    async fn with(owner: Option<&str>, access: Access) -> Self {
        let (host, mut helper) = tokio::io::duplex(1 << 20);
        let (reader, writer) = tokio::io::split(host);
        let started = Started {
            reader: Box::new(reader),
            writer: Box::new(writer),
            child: None,
            showing: None,
            encodable: vec![Codec::H264, Codec::Hevc],
            largest: (4096, 2304),
            access,
            away: None,
        };
        let calls = Calls {
            notice: Arc::new(|names| Notice {
                watching: names.join(", "),
                stop: "Stop".to_owned(),
            }),
            stopped: Arc::new(|| {}),
            problem: Arc::new(|_| {}),
        };
        let owner = owner.map(str::to_owned);
        let (owners, watching) = watch::channel(owner.clone());
        let (live, reader) = Live::new(started, Wanted::Screen, calls, owner, watching);
        let (events, receiver) = mpsc::channel(16);
        tokio::spawn(live.run(reader, receiver));
        let display = Display {
            id: 1,
            width: 1512.0,
            height: 982.0,
            scale: 2.0,
        };
        let sources = Sources {
            displays: vec![display],
            windows: Vec::new(),
        };
        helper
            .write_all(&link::json(&FromHelper::Sources { sources }))
            .await
            .unwrap();
        Self {
            helper,
            events,
            owner: owners,
            viewers: Vec::new(),
            seated: false,
        }
    }

    async fn renews(&self) -> bool {
        let (reply, renews) = oneshot::channel();
        self.events.send(Event::Renew(reply)).await.unwrap();
        renews.await.unwrap()
    }

    async fn watch(
        &mut self,
        id: &str,
        size: Size,
        decoders: Vec<Decoder>,
        opened: bool,
    ) -> Arc<Mailbox> {
        self.watch_source(id, size, decoders, opened, None).await
    }

    async fn watch_source(
        &mut self,
        id: &str,
        size: Size,
        decoders: Vec<Decoder>,
        opened: bool,
        binding: Option<u64>,
    ) -> Arc<Mailbox> {
        let (seated, seat) = oneshot::channel();
        let viewer = Viewer {
            id: id.to_owned(),
            person: "ana".to_owned(),
            name: "Ana".to_owned(),
            local: false,
        };
        let mailbox = Arc::new(Mailbox::default());
        self.viewers.push(Arc::clone(&mailbox));
        self.events
            .send(Event::Join {
                window: binding.map(|binding| WindowViewer {
                    binding,
                    begin_input: Box::new(|generation| generation == 2),
                }),
                viewer,
                seat: 1,
                open: oneshot::channel().0,
                seated,
                mailbox: Arc::clone(&mailbox),
            })
            .await
            .unwrap();
        self.seated = seat.await.is_ok();
        self.say(
            id,
            ToScreen::Watch {
                size,
                decoders,
                anchors: false,
                opened,
                command_key: false,
            },
        )
        .await;
        mailbox
    }

    async fn tell(&mut self, said: FromHelper) {
        self.helper.write_all(&link::json(&said)).await.unwrap();
    }

    async fn picture(&mut self, index: usize) -> Frame {
        let mailbox = &self.viewers[index];
        loop {
            if let Some(bytes) = mailbox.pictures.take() {
                return Frame::decode(&bytes).unwrap();
            }
            mailbox.ready.notified().await;
        }
    }

    async fn leave(&self, viewer: &str) {
        self.events
            .send(Event::Leave {
                viewer: viewer.to_owned(),
                seat: 1,
            })
            .await
            .unwrap();
    }

    async fn say(&self, viewer: &str, message: ToScreen) {
        self.events
            .send(Event::Message {
                viewer: viewer.to_owned(),
                seat: 1,
                message,
            })
            .await
            .unwrap();
    }

    async fn next<T>(&mut self, mut wanted: impl FnMut(ToHelper) -> Option<T>) -> T {
        loop {
            let heard = link::read::<ToHelper>(&mut self.helper).await.unwrap();
            if let Some(Message::Said(said)) = heard
                && let Some(found) = wanted(said)
            {
                return found;
            }
        }
    }

    async fn generation(&mut self) -> u64 {
        self.next(|said| match said {
            ToHelper::Capture(capture) => Some(capture.generation),
            _ => None,
        })
        .await
    }

    async fn key(&mut self, generation: u64, data: &'static [u8]) {
        let frame = link::frame(
            generation,
            &Encoded {
                codec: Codec::Hevc,
                kind: FrameKind::Key,
                detail: None,
                mark: None,
                region: None,
                data: Bytes::from_static(data),
            },
        );
        self.helper.write_all(&frame).await.unwrap();
    }

    async fn capture(&mut self) -> (u32, u32, Codec) {
        self.next(|said| match said {
            ToHelper::Capture(capture) => {
                Some((capture.width, capture.height, capture.settings.format.codec))
            }
            _ => None,
        })
        .await
    }
}

#[tokio::test(start_paused = true)]
async fn a_helper_that_may_not_record_ends_for_a_newer_answer_only_while_no_question_waits() {
    let mut computer = Computer::with(
        None,
        Access {
            screen: false,
            input: false,
        },
    )
    .await;
    tokio::time::advance(ASK_SETTLES).await;

    computer.events.send(Event::Ask).await.unwrap();
    computer
        .next(|said| matches!(said, ToHelper::Ask).then_some(()))
        .await;
    assert!(!computer.renews().await);

    tokio::time::advance(ASK_SETTLES).await;
    assert!(computer.renews().await);
    computer
        .next(|said| matches!(said, ToHelper::Quit).then_some(()))
        .await;
}

#[tokio::test]
async fn another_account_that_signs_in_ends_the_screen_of_the_last_one() {
    let mut computer = Computer::serving(Some("maya")).await;
    computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    computer.capture().await;
    computer.owner.send_replace(Some("ana".to_owned()));
    computer
        .next(|said| matches!(said, ToHelper::Quit).then_some(()))
        .await;
}

#[tokio::test(start_paused = true)]
async fn controller_rate_cuts_reach_screen_capture_without_a_tick() {
    let mut computer = Computer::start().await;
    computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    computer.capture().await;
    for bitrate in [6_000_000, 2_000_000] {
        computer.say("phone", ToScreen::Rate { bitrate }).await;
    }
    computer
        .say(
            "phone",
            ToScreen::Paste {
                text: "done".to_owned(),
            },
        )
        .await;
    let mut rates = Vec::new();
    computer
        .next(|said| match said {
            ToHelper::Encoder {
                command: EncoderCommand::Bitrate(bitrate),
            } => {
                rates.push(bitrate);
                None
            }
            ToHelper::Paste { .. } => Some(()),
            _ => None,
        })
        .await;
    assert_eq!(rates, [6_000_000, 2_000_000]);
}

#[tokio::test(start_paused = true)]
async fn a_repair_carries_the_latest_reference_without_waiting_for_a_tick() {
    let mut computer = Computer::start().await;
    let size = view(390, 844, 3.0);
    computer.watch("phone", size, vec![HEVC], true).await;
    computer.capture().await;
    computer
        .say(
            "phone",
            ToScreen::Watch {
                size,
                decoders: vec![HEVC],
                anchors: true,
                opened: false,
                command_key: false,
            },
        )
        .await;
    let generation = computer.generation().await;
    for (kind, mark) in [(FrameKind::Key, Some(42)), (FrameKind::Delta, None)] {
        let bytes = link::frame(
            generation,
            &Encoded {
                codec: Codec::Hevc,
                kind,
                mark,
                detail: None,
                region: None,
                data: Bytes::from_static(b"video"),
            },
        );
        computer.helper.write_all(&bytes).await.unwrap();
        let frame = computer.picture(0).await.id;
        let message = if mark.is_some() {
            ToScreen::Ack { frame }
        } else {
            ToScreen::Lost { frame }
        };
        computer.say("phone", message).await;
    }
    let repair = computer
        .next(|message| match message {
            ToHelper::Encoder {
                command: EncoderCommand::Recover(marks),
            } => Some(marks),
            ToHelper::Encoder {
                command: EncoderCommand::Held(_),
            } => panic!("confirmations must travel with recovery"),
            _ => None,
        })
        .await;
    assert_eq!(repair, [42]);
}

#[tokio::test(start_paused = true)]
async fn simultaneous_viewers_share_the_first_picture_on_startup() {
    let mut computer = Computer::start().await;
    computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    computer.capture().await;
    for name in ["tablet", "laptop"] {
        computer
            .watch(name, view(390, 844, 3.0), vec![HEVC], false)
            .await;
    }
    computer
        .say(
            "phone",
            ToScreen::Paste {
                text: "ready".to_owned(),
            },
        )
        .await;
    let key_requested = computer
        .next(|said| match said {
            ToHelper::Encoder {
                command: EncoderCommand::Keyframe,
            } => Some(true),
            ToHelper::Paste { .. } => Some(false),
            _ => None,
        })
        .await;
    assert!(!key_requested);
}

#[tokio::test]
async fn the_capture_follows_the_view_that_acts_last_and_its_input_reaches_the_computer() {
    let mut computer = Computer::start().await;
    computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    assert_eq!(computer.capture().await, (1170, 760, Codec::Hevc));

    computer
        .watch("laptop", view(1440, 900, 2.0), Vec::new(), false)
        .await;
    assert_eq!(computer.capture().await, (1170, 760, Codec::H264));

    let click = Input::Mouse {
        action: MouseAction::Press,
        x: 10.0,
        y: 20.0,
        button: MouseButton::Left,
        clicks: 1,
        delta_x: 0.0,
        delta_y: 0.0,
        modifiers: 0,
    };
    computer
        .say(
            "laptop",
            ToScreen::Input {
                input: click.clone(),
            },
        )
        .await;
    assert_eq!(computer.capture().await, (2772, 1800, Codec::H264));
    let input = computer
        .next(|said| match said {
            ToHelper::Input { input } => Some(input),
            _ => None,
        })
        .await;
    assert_eq!(input, click);
}

#[tokio::test(start_paused = true)]
async fn slow_and_late_viewers_get_only_the_active_cursor_and_can_return_to_an_old_one() {
    async fn cursor(mailbox: &Mailbox, id: u64) -> State {
        loop {
            if let Some(Update::State(state)) = mailbox.take()
                && state.pointer.is_some_and(|at| at.shape == id)
            {
                return state;
            }
            mailbox.ready.notified().await;
        }
    }

    let mut computer = Computer::start().await;
    let size = view(400, 800, 2.0);
    let fast = computer.watch("laptop", size, vec![HEVC], true).await;
    let phone = computer.watch("phone", size, vec![HEVC], false).await;
    let generation = computer.generation().await;
    let image = |id| FromHelper::Shape {
        shape: Shape {
            id,
            png: id.to_string(),
            x: 0.,
            y: 0.,
            width: 12.,
            height: 24.,
        },
    };
    let point = |shape| FromHelper::Pointer {
        generation,
        pointer: Some(Pointer {
            x: 10.,
            y: 20.,
            shape,
        }),
    };
    for id in 1..=300 {
        computer.tell(image(id)).await;
        computer.tell(point(id)).await;
    }
    cursor(&fast, 300).await;
    let state = cursor(&phone, 300).await;
    assert_eq!(state.shapes.len(), 1);
    assert_eq!(state.shapes[0].id, 300);

    let late = computer.watch("tablet", size, vec![HEVC], false).await;
    let state = cursor(&late, 300).await;
    assert_eq!(state.shapes.len(), 1);
    assert_eq!(state.shapes[0].id, 300);

    computer.tell(point(299)).await;
    for viewer in [&phone, &late] {
        let state = cursor(viewer, 299).await;
        assert_eq!(state.shapes.len(), 1);
        assert_eq!(state.shapes[0].id, 299);
    }
    computer.tell(image(1)).await;
    computer.tell(point(1)).await;
    assert_eq!(cursor(&phone, 1).await.shapes[0].id, 1);
}

#[test]
fn motion_is_latest_only_but_never_displaces_a_pending_screen_change() {
    let mailbox = Mailbox::default();
    let pointer = Some(Pointer {
        x: 12.,
        y: 24.,
        shape: 7,
    });
    mailbox.motion(pointer);
    mailbox.put(
        State {
            copied: Some("keep".into()),
            control: true,
            ..State::default()
        },
        None,
    );
    mailbox.motion(pointer);
    let Some(Update::State(state)) = mailbox.take() else {
        panic!("lost screen state")
    };
    assert!(state.control);
    assert_eq!(state.copied.as_deref(), Some("keep"));
    assert_eq!(state.pointer, pointer);
    mailbox.motion(None);
    mailbox.motion(pointer);
    assert_eq!(
        mailbox.next(),
        Some(viewer::json(&Update::Motion { pointer }))
    );
    let picture = Bytes::from_static(&[viewer::UNCHANGED]);
    assert!(mailbox.pictures.push(picture.clone()));
    mailbox.motion(pointer);
    assert_eq!(mailbox.next(), Some(picture));
    mailbox.motion(None);
    let hidden = mailbox.take().unwrap();
    assert_eq!(serde_json::to_string(&hidden).unwrap(), r#"{"move":null}"#);
    assert!(mailbox.take().is_none());
}

#[test]
fn a_slow_viewer_keeps_copied_text_only_while_controlling_the_same_screen() {
    let state = State {
        control: true,
        source: Some(Source::Display { id: 1 }),
        access: Access {
            screen: true,
            input: true,
        },
        ..State::default()
    };
    for (index, next) in [
        state.clone(),
        State {
            control: false,
            ..state.clone()
        },
        State {
            away: Some(Away::Locked),
            ..state.clone()
        },
        State {
            access: Access::default(),
            ..state.clone()
        },
        State {
            source: Some(Source::Display { id: 2 }),
            ..state.clone()
        },
    ]
    .into_iter()
    .enumerate()
    {
        let mailbox = Mailbox::default();
        mailbox.put(
            State {
                copied: Some("copied".into()),
                ..state.clone()
            },
            None,
        );
        mailbox.put(next, None);
        let Some(Update::State(view)) = mailbox.take() else {
            panic!("missing state")
        };
        assert_eq!(view.copied.as_deref(), (index == 0).then_some("copied"));
    }
}

#[tokio::test(start_paused = true)]
async fn suspended_capture_ends_pressed_keys_and_ignores_late_clipboard_and_motion() {
    let mut computer = Computer::start().await;
    let mailbox = computer
        .watch("phone", view(400, 800, 2.0), vec![HEVC], true)
        .await;
    let generation = computer.generation().await;
    let key = |action| Input::Key {
        action,
        code: "ShiftLeft".into(),
        key: "Shift".into(),
        key_code: 16,
        text: None,
        modifiers: 0,
    };
    computer
        .say(
            "phone",
            ToScreen::Input {
                input: key(KeyAction::Down),
            },
        )
        .await;
    let next_action = |said| match said {
        ToHelper::Input { input } => Some(Some(input)),
        ToHelper::Stop => Some(None),
        _ => None,
    };
    assert_eq!(computer.next(next_action).await, Some(key(KeyAction::Down)));
    let pointer = Some(Pointer {
        x: 10.,
        y: 15.,
        shape: 1,
    });
    computer
        .tell(FromHelper::Pointer {
            generation,
            pointer,
        })
        .await;
    computer
        .tell(FromHelper::Away {
            away: Some(Away::Locked),
        })
        .await;
    assert_eq!(computer.next(next_action).await, Some(key(KeyAction::Up)));
    assert_eq!(computer.next(next_action).await, None);
    computer
        .tell(FromHelper::Copied {
            generation,
            text: "stale".into(),
        })
        .await;
    computer
        .tell(FromHelper::Pointer {
            generation,
            pointer,
        })
        .await;
    computer
        .tell(FromHelper::Away {
            away: Some(Away::AnotherAccount),
        })
        .await;
    loop {
        if let Some(Update::State(state)) = mailbox.take()
            && state.away == Some(Away::AnotherAccount)
        {
            assert!(state.pointer.is_none());
            assert!(state.copied.is_none());
            break;
        }
        mailbox.ready.notified().await;
    }
    computer
        .say(
            "phone",
            ToScreen::Input {
                input: key(KeyAction::Down),
            },
        )
        .await;
    computer
        .say(
            "phone",
            ToScreen::Paste {
                text: "late".into(),
            },
        )
        .await;
    computer.leave("phone").await;
    let clean = computer
        .next(|said| match said {
            ToHelper::Input { .. } | ToHelper::Paste { .. } => Some(false),
            ToHelper::Notice { notice: None } => Some(true),
            _ => None,
        })
        .await;
    assert!(clean);
}

#[tokio::test(start_paused = true)]
async fn late_cursor_and_clipboard_from_before_lock_cannot_reach_the_resumed_desktop() {
    let mut computer = Computer::start().await;
    let phone = computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    let retired = computer.generation().await;
    computer
        .tell(FromHelper::Away {
            away: Some(Away::Locked),
        })
        .await;
    computer.tell(FromHelper::Away { away: None }).await;
    let resumed = computer.generation().await;
    assert_ne!(retired, resumed);
    let pointer = Some(Pointer {
        x: 123.,
        y: 12.,
        shape: 1,
    });
    computer
        .tell(FromHelper::Pointer {
            generation: retired,
            pointer,
        })
        .await;
    computer
        .tell(FromHelper::Copied {
            generation: retired,
            text: "retired".into(),
        })
        .await;
    computer
        .tell(FromHelper::Access {
            access: Access {
                screen: true,
                input: false,
            },
        })
        .await;
    loop {
        if let Some(Update::State(state)) = phone.take() {
            assert!(state.copied.is_none());
            assert!(state.pointer.is_none());
            if state.access.screen && !state.access.input {
                break;
            }
        }
        phone.ready.notified().await;
    }
    computer
        .tell(FromHelper::Pointer {
            generation: resumed,
            pointer,
        })
        .await;
    computer
        .tell(FromHelper::Copied {
            generation: resumed,
            text: "current".into(),
        })
        .await;
    loop {
        if let Some(Update::State(state)) = phone.take()
            && let Some(text) = state.copied
        {
            assert_eq!(text, "current");
            assert_eq!(state.pointer, pointer);
            break;
        }
        phone.ready.notified().await;
    }
}

#[tokio::test(start_paused = true)]
async fn text_copied_on_the_computer_goes_only_to_the_viewer_in_control() {
    let mut computer = Computer::start().await;
    let phone = computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    let generation = computer.generation().await;
    let laptop = computer
        .watch("laptop", view(1440, 900, 2.0), Vec::new(), false)
        .await;
    assert!(!computer.renews().await);
    computer
        .tell(FromHelper::Copied {
            generation,
            text: "secret".to_owned(),
        })
        .await;
    let copied = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(Update::State(State {
                copied: Some(text), ..
            })) = phone.take()
            {
                break text;
            }
            phone.ready.notified().await;
        }
    })
    .await
    .expect("the controlling viewer received the clipboard");
    assert_eq!(copied, "secret");
    let Some(Update::State(watching)) = laptop.take() else {
        panic!("the other viewer was watching")
    };
    assert!(!watching.control && watching.copied.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_late_error_from_the_retired_capture_does_not_stop_the_replacement() {
    let mut computer = Computer::start().await;
    computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    let old = computer.generation().await;
    computer
        .tell(FromHelper::Away {
            away: Some(Away::Locked),
        })
        .await;
    computer
        .next(|said| matches!(said, ToHelper::Stop).then_some(()))
        .await;
    computer.tell(FromHelper::Away { away: None }).await;
    let current = computer.generation().await;
    let failure = |generation| FromHelper::Failed {
        generation: Some(generation),
        problem: "capture ended".into(),
    };
    computer.tell(failure(old)).await;
    computer.key(current, b"current").await;
    let frame = tokio::time::timeout(Duration::from_millis(500), computer.picture(0))
        .await
        .unwrap();
    assert_eq!(frame.data.as_ref(), b"current");
    computer.tell(failure(current)).await;
    assert_ne!(computer.generation().await, current);
}

#[tokio::test(start_paused = true)]
async fn locking_retires_unread_pictures_and_drops_pre_lock_frames_even_after_unlock() {
    let mut computer = Computer::start().await;
    let view = view(390, 844, 3.0);
    computer.watch("phone", view, vec![HEVC], true).await;
    let old = computer.generation().await;
    computer.key(old, b"unread").await;
    computer
        .tell(FromHelper::Away {
            away: Some(Away::Locked),
        })
        .await;
    computer
        .next(|said| matches!(said, ToHelper::Stop).then_some(()))
        .await;
    computer.key(old, b"late").await;
    computer.watch("tablet", view, vec![HEVC], false).await;
    computer.tell(FromHelper::Away { away: None }).await;
    let new = computer.generation().await;
    assert_ne!(old, new);
    computer.key(old, b"before lock").await;
    computer.key(new, b"new").await;
    for index in 0..computer.viewers.len() {
        assert_eq!(computer.picture(index).await.data.as_ref(), b"new");
    }
}

#[tokio::test(start_paused = true)]
async fn refreshing_access_keeps_the_chosen_window_when_its_list_returns() {
    let mut computer = Computer::start().await;
    let mailbox = computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    computer.generation().await;
    let sources = Sources {
        displays: vec![Display {
            id: 1,
            width: 1512.0,
            height: 982.0,
            scale: 2.0,
        }],
        windows: vec![crate::link::Window {
            id: 32,
            native: 32,
            pid: 16,
            x: 0.0,
            y: 0.0,
            app: "Editor".into(),
            title: "Note".into(),
            width: 700.0,
            height: 500.0,
            scale: 2.0,
        }],
    };
    computer
        .tell(FromHelper::Sources {
            sources: sources.clone(),
        })
        .await;
    loop {
        if let Some(Update::State(State {
            sources: Some(seen),
            ..
        })) = mailbox.take()
            && !seen.windows.is_empty()
        {
            break;
        }
        mailbox.ready.notified().await;
    }
    let window = Source::Window { id: 32 };
    computer
        .say("phone", ToScreen::Show { source: window })
        .await;
    let selected = computer.generation().await;
    computer
        .tell(FromHelper::Access {
            access: Access::default(),
        })
        .await;
    computer
        .tell(FromHelper::Sources {
            sources: Sources::default(),
        })
        .await;
    loop {
        if let Some(Update::State(state)) = mailbox.take()
            && state.sources == Some(Sources::default())
        {
            assert!(state.source.is_none());
            assert!(!state.access.screen);
            break;
        }
        mailbox.ready.notified().await;
    }
    computer
        .tell(FromHelper::Access {
            access: Access {
                screen: true,
                input: true,
            },
        })
        .await;
    computer.tell(FromHelper::Sources { sources }).await;
    let (current, resumed) = computer
        .next(|message| match message {
            ToHelper::Capture(capture) => Some((capture.generation, capture.source)),
            _ => None,
        })
        .await;
    assert_ne!(current, selected);
    assert_eq!(resumed, window);
}

#[tokio::test(start_paused = true)]
async fn a_resize_preserves_capture_but_returning_to_the_same_display_does_not() {
    let mut computer = Computer::start().await;
    let mailbox = computer
        .watch("phone", view(390, 844, 3.0), vec![HEVC], true)
        .await;
    let first = computer.generation().await;
    computer
        .say(
            "phone",
            ToScreen::Size {
                size: view(840, 390, 2.0),
            },
        )
        .await;
    assert_eq!(computer.generation().await, first);

    let displays = [1, 2]
        .into_iter()
        .map(|id| Display {
            id,
            width: 1512.0,
            height: 982.0,
            scale: 2.0,
        })
        .collect();
    computer
        .tell(FromHelper::Sources {
            sources: Sources {
                displays,
                windows: Vec::new(),
            },
        })
        .await;
    loop {
        if let Some(Update::State(State {
            sources: Some(sources),
            ..
        })) = mailbox.take()
            && sources.displays.len() == 2
        {
            break;
        }
        mailbox.ready.notified().await;
    }
    let display = |id| ToScreen::Show {
        source: Source::Display { id },
    };
    computer.say("phone", display(2)).await;
    let second = computer.generation().await;
    assert_ne!(second, first);
    computer.say("phone", display(1)).await;
    let returned = computer.generation().await;
    assert_ne!(returned, first);
    assert_ne!(returned, second);
    computer.key(first, b"old first").await;
    computer.key(second, b"old second").await;
    computer.key(returned, b"current").await;
    assert_eq!(computer.picture(0).await.data.as_ref(), b"current");
}

#[tokio::test]
async fn a_replaced_screen_pipe_cannot_send_late_clipboard_or_input_messages() {
    let mut computer = Computer::start().await;
    computer
        .watch("phone", view(800, 600, 1.0), Vec::new(), true)
        .await;
    for message in [
        ToScreen::Paste {
            text: "stale".to_owned(),
        },
        ToScreen::Input {
            input: Input::Text {
                text: "stale".to_owned(),
            },
        },
    ] {
        computer
            .events
            .send(Event::Message {
                viewer: "phone".into(),
                seat: 0,
                message,
            })
            .await
            .unwrap();
    }
    for text in [
        String::new(),
        "cut\0here".to_owned(),
        "é".repeat(MOST_CLIPBOARD / 2 + 1),
    ] {
        computer.say("phone", ToScreen::Paste { text }).await;
    }
    let current = "é".repeat(MOST_CLIPBOARD / 2);
    let paste = viewer::json(&serde_json::json!({"type": "paste", "text": current}));
    computer
        .say("phone", viewer::from_json(&paste).unwrap())
        .await;
    let text = computer
        .next(|said| match said {
            ToHelper::Paste { text }
            | ToHelper::Input {
                input: Input::Text { text },
            } => Some(text),
            _ => None,
        })
        .await;
    assert_eq!(text, current);
}

#[tokio::test]
async fn queued_hover_keeps_the_last_position_before_each_click_and_every_drag() {
    let mouse = |action, button, x| ToHelper::Input {
        input: Input::Mouse {
            action,
            button,
            x,
            y: 10.0,
            clicks: 1,
            delta_x: 0.0,
            delta_y: 0.0,
            modifiers: 0,
        },
    };
    let (send, queue) = mpsc::channel(8);
    let (mut helper, writer) = tokio::io::duplex(4096);
    let commands = [
        mouse(MouseAction::Move, MouseButton::None, 1.0),
        mouse(MouseAction::Move, MouseButton::None, 2.0),
        mouse(MouseAction::Press, MouseButton::Left, 2.0),
        mouse(MouseAction::Move, MouseButton::None, 3.0),
        mouse(MouseAction::Move, MouseButton::None, 4.0),
        mouse(MouseAction::Release, MouseButton::Left, 4.0),
    ];
    for command in &commands {
        send.try_send(command.clone()).unwrap();
    }
    drop(send);
    write_commands(Box::new(writer), queue, Arc::default()).await;
    for expected in &commands[1..] {
        let Some(Message::Said(actual)) = link::read::<ToHelper>(&mut helper).await.unwrap() else {
            panic!("missing input")
        };
        assert_eq!(expected, &actual);
    }
    assert!(link::read::<ToHelper>(&mut helper).await.unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn opening_another_view_keeps_the_chord_until_its_controller_leaves() {
    let mut computer = Computer::start().await;
    let size = view(400, 800, 2.0);
    computer.watch("phone", size, vec![HEVC], true).await;
    computer.generation().await;
    let key = |action| Input::Key {
        action,
        key: "Shift".into(),
        code: "ShiftLeft".into(),
        text: None,
        key_code: 16,
        modifiers: 0,
    };
    computer
        .say(
            "phone",
            ToScreen::Input {
                input: key(KeyAction::Down),
            },
        )
        .await;
    computer.watch("tablet", size, vec![HEVC], true).await;
    let marker = "same controller".to_owned();
    computer
        .say(
            "phone",
            ToScreen::Paste {
                text: marker.clone(),
            },
        )
        .await;
    computer.leave("phone").await;
    computer
        .say(
            "tablet",
            ToScreen::Input {
                input: key(KeyAction::Up),
            },
        )
        .await;
    let done = Input::Text {
        text: "done".into(),
    };
    computer
        .say(
            "tablet",
            ToScreen::Input {
                input: done.clone(),
            },
        )
        .await;
    let take = |said| match said {
        ToHelper::Input { .. } | ToHelper::Paste { .. } => Some(said),
        _ => None,
    };
    assert_eq!(
        computer.next(take).await,
        ToHelper::Input {
            input: key(KeyAction::Down)
        }
    );
    assert_eq!(computer.next(take).await, ToHelper::Paste { text: marker });
    assert_eq!(
        computer.next(take).await,
        ToHelper::Input {
            input: key(KeyAction::Up)
        }
    );
    assert_eq!(computer.next(take).await, ToHelper::Input { input: done });
}

fn mouse(action: MouseAction, button: MouseButton, x: f64) -> Input {
    Input::Mouse {
        action,
        button,
        x,
        y: 20.,
        clicks: 1,
        delta_x: 0.,
        delta_y: 0.,
        modifiers: 0,
    }
}

#[tokio::test(start_paused = true)]
async fn switching_windows_reuses_the_catalog_but_not_the_first_viewer() {
    let mut computer = Computer::start().await;
    let (reply, listing) = oneshot::channel();
    computer.events.send(Event::Catalog(reply)).await.unwrap();
    let (mut catalog, priority) = listing.await.unwrap();
    let window = |id| Window {
        id,
        pid: 52,
        native: u64::from(id),
        app: "Editor".into(),
        title: "Untitled".into(),
        x: 0.,
        y: 0.,
        width: 720.,
        height: 480.,
        scale: 1.,
    };
    let windows = vec![window(1), window(2)];
    let first = windows[0].identity();
    let second = windows[1].identity();
    computer
        .tell(FromHelper::Sources {
            sources: Sources {
                windows,
                ..Sources::default()
            },
        })
        .await;
    catalog.wait_for(|c| c.windows.len() == 2).await.unwrap();
    for (id, target) in [(7, Some(first)), (7, None), (8, Some(second))] {
        let (reply, receipt) = oneshot::channel();
        priority
            .send(Event::Fence {
                id,
                target,
                generation: 1,
                operator: None,
                writer: None,
                reply,
            })
            .await
            .unwrap();
        let serial = computer
            .next(|message| match message {
                ToHelper::Fence {
                    serial,
                    target: actual,
                    ..
                } => {
                    assert_eq!(actual, target);
                    Some(serial)
                }
                ToHelper::Quit | ToHelper::Capture(_) => {
                    panic!("changed source before the new viewer joined")
                }
                _ => None,
            })
            .await;
        let size = view(720, 480, 1.);
        if target.is_none() {
            computer
                .watch_source("late", size, vec![HEVC], true, Some(id))
                .await;
            assert!(!computer.seated);
            assert!(!computer.renews().await);
            assert!(catalog.borrow().watchers.is_empty());
        }
        computer
            .tell(FromHelper::Fenced {
                serial,
                accepted: true,
            })
            .await;
        assert!(receipt.await.unwrap());
        if let Some(window) = target {
            computer.watch("desk", size, vec![HEVC], false).await;
            assert!(!computer.seated);
            computer
                .watch_source("phone", size, vec![HEVC], true, Some(id))
                .await;
            assert!(computer.seated);
            let captured = computer
                .next(|message| match message {
                    ToHelper::Capture(capture) => Some(capture.source),
                    _ => None,
                })
                .await;
            assert_eq!(captured, Source::Window { id: window.id });
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_private_window_needs_a_fenced_writer_and_a_fresh_picture_and_never_falls_back() {
    let mut computer = Computer::start().await;
    let mut window = Window {
        id: 33,
        pid: 52,
        native: 0x1_0000_0021,
        app: "Editor".into(),
        title: "Untitled".into(),
        x: 100.,
        y: 160.,
        width: 720.,
        height: 480.,
        scale: 1.,
    };
    let sources = |window| FromHelper::Sources {
        sources: Sources {
            displays: vec![Display {
                id: 1,
                width: 1920.,
                height: 1080.,
                scale: 1.,
            }],
            windows: vec![window],
        },
    };
    let (reply, listing) = oneshot::channel();
    computer.events.send(Event::Catalog(reply)).await.unwrap();
    let (mut catalog, priority) = listing.await.unwrap();
    computer.tell(sources(window.clone())).await;
    catalog.wait_for(|c| !c.windows.is_empty()).await.unwrap();
    let target = window.identity();
    let press = mouse(MouseAction::Press, MouseButton::Left, 15.);
    let release = mouse(MouseAction::Release, MouseButton::Left, 15.);
    let gesture = |input| ToScreen::WindowInput {
        generation: 2,
        input,
    };
    let mut before = 0;
    for generation in 1..=2 {
        let writing = generation == 2;
        let (reply, accepted) = oneshot::channel();
        priority
            .send(Event::Fence {
                id: 7,
                target: Some(target),
                generation,
                operator: None,
                writer: writing.then(|| "phone".to_owned()),
                reply,
            })
            .await
            .unwrap();
        let serial = computer
            .next(|command| match command {
                ToHelper::Fence {
                    serial,
                    target: actual,
                    writing: hands,
                } => {
                    assert_eq!(actual, Some(target));
                    assert_eq!(hands, writing);
                    Some(serial)
                }
                ToHelper::Paste { .. } | ToHelper::Input { .. } | ToHelper::WindowInput { .. } => {
                    panic!("watching gave access")
                }
                _ => None,
            })
            .await;
        if writing {
            computer.say("phone", gesture(release.clone())).await;
        }
        computer
            .tell(FromHelper::Fenced {
                serial,
                accepted: true,
            })
            .await;
        assert!(accepted.await.unwrap());
        if !writing {
            let size = view(720, 480, 1.);
            computer
                .watch_source("phone", size, vec![HEVC], true, Some(7))
                .await;
            computer
                .watch_source("tablet", size, vec![HEVC], true, Some(7))
                .await;
            catalog.wait_for(|c| c.watchers.len() == 2).await.unwrap();
            let capture = computer
                .next(|command| match command {
                    ToHelper::Capture(capture) => {
                        assert_eq!(capture.source, Source::Window { id: target.id });
                        Some(capture.generation)
                    }
                    _ => None,
                })
                .await;
            computer.key(capture, b"before").await;
            before = computer.picture(0).await.id;
            computer.say("phone", ToScreen::Ack { frame: before }).await;
            computer
                .say(
                    "phone",
                    ToScreen::Paste {
                        text: "private".into(),
                    },
                )
                .await;
            computer
                .say(
                    "phone",
                    ToScreen::Input {
                        input: Input::Text {
                            text: "not permitted".into(),
                        },
                    },
                )
                .await;
            computer
                .say(
                    "phone",
                    ToScreen::Show {
                        source: Source::Display { id: 1 },
                    },
                )
                .await;
            computer
                .say(
                    "phone",
                    gesture(mouse(MouseAction::Move, MouseButton::None, 10.)),
                )
                .await;
            computer.say("phone", gesture(press.clone())).await;
            assert!(!computer.renews().await);
            continue;
        }
        for (index, expected) in [Some(2), None].into_iter().enumerate() {
            let Some(Update::State(state)) = computer.viewers[index].take() else {
                panic!("the new generation must be visible before its first picture");
            };
            assert_eq!(state.generation, expected);
            assert_eq!(state.control, expected.is_some());
            assert!(
                state
                    .sources
                    .is_none_or(|s| s.windows.is_empty() && s.displays.is_empty())
            );
        }
        let send = |generation, text: &str| ToScreen::WindowInput {
            generation,
            input: Input::Text { text: text.into() },
        };
        computer.say("phone", ToScreen::Ack { frame: before }).await;
        computer.say("phone", send(2, "before presentation")).await;
        assert!(!computer.renews().await);
        assert!(catalog.borrow().last_input.is_none());
        computer.key(1, b"after").await;
        let frame = computer.picture(0).await.id;
        computer.say("phone", ToScreen::Ack { frame }).await;
        computer.say("phone", ToScreen::Ack { frame }).await;
        computer.say("tablet", send(2, "spectator")).await;
        computer.say("phone", send(1, "old")).await;
        computer.say("phone", send(2, "permitted")).await;
        let mut edge = press.clone();
        if let Input::Mouse { x, y, .. } = &mut edge {
            (*x, *y) = (720_f64.next_down(), 480_f64.next_down());
        }
        computer.say("phone", gesture(edge.clone())).await;
        if let Input::Mouse { x, y, .. } = &mut edge {
            (*x, *y) = (719., 479.);
        }
        for expected in [
            press.clone(),
            release.clone(),
            Input::Text {
                text: "permitted".into(),
            },
            edge,
        ] {
            let (sent, input) = computer
                .next(|command| match command {
                    ToHelper::WindowInput { serial, input } => Some((serial, input)),
                    ToHelper::Input { .. } | ToHelper::Paste { .. } => {
                        panic!("unscoped access")
                    }
                    _ => None,
                })
                .await;
            assert_eq!(sent, serial);
            assert_eq!(input, expected);
        }
        computer.leave("phone").await;
        catalog.wait_for(|c| c.interruption > 0).await.unwrap();
        catalog.wait_for(|c| c.watchers.len() == 1).await.unwrap();
        assert_eq!(catalog.borrow().physical, 0);
        computer.tell(FromHelper::Interrupted).await;
        catalog.wait_for(|c| c.physical == 1).await.unwrap();
    }
    window.pid += 1;
    computer.tell(sources(window)).await;
    computer
        .next(|command| match command {
            ToHelper::Capture(capture) if matches!(capture.source, Source::Display { .. }) => {
                panic!("switched to the desktop")
            }
            ToHelper::Quit => Some(()),
            _ => None,
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_delayed_viewport_update_cannot_end_another_viewers_drag() {
    let mut computer = Computer::start().await;
    let size = view(400, 800, 2.0);
    computer.watch("phone", size, vec![HEVC], true).await;
    computer.generation().await;
    computer.watch("tablet", size, vec![HEVC], false).await;
    let look = |claim: bool| {
        serde_json::from_value::<ToScreen>(serde_json::json!({
            "type": "look", "source": { "kind": "display", "id": 1 }, "region": null, "claim": claim
        }))
        .unwrap()
    };
    let left = MouseButton::Left;
    let press = mouse(MouseAction::Press, left, 10.);
    let moved = mouse(MouseAction::Move, left, 20.);
    let end = Input::Text {
        text: "done".into(),
    };
    for (viewer, message) in [
        (
            "phone",
            ToScreen::Input {
                input: press.clone(),
            },
        ),
        ("tablet", look(false)),
        (
            "phone",
            ToScreen::Input {
                input: moved.clone(),
            },
        ),
        ("tablet", look(true)),
        (
            "phone",
            ToScreen::Input {
                input: mouse(MouseAction::Release, left, 30.),
            },
        ),
        ("tablet", ToScreen::Input { input: end.clone() }),
    ] {
        computer.say(viewer, message).await;
    }
    for expected in [press, moved, mouse(MouseAction::Release, left, 20.), end] {
        let actual = computer
            .next(|said| match said {
                ToHelper::Input { input } => Some(input),
                _ => None,
            })
            .await;
        assert_eq!(actual, expected);
    }
}

#[tokio::test(start_paused = true)]
async fn control_handoff_ends_the_old_drag_before_input_and_discards_late_releases() {
    let mut computer = Computer::start().await;
    let size = view(400, 800, 2.0);
    computer.watch("phone", size, vec![HEVC], true).await;
    computer.generation().await;
    computer.watch("tablet", size, vec![HEVC], false).await;
    let key = |action| Input::Key {
        action,
        key: "Shift".into(),
        code: "ShiftLeft".into(),
        text: None,
        key_code: 16,
        modifiers: 0,
    };
    let left = MouseButton::Left;
    let end = Input::Text {
        text: "done".into(),
    };
    for (id, input) in [
        ("phone", key(KeyAction::Down)),
        ("phone", mouse(MouseAction::Press, left, 11.)),
        ("tablet", mouse(MouseAction::Move, MouseButton::None, 99.)),
        ("tablet", key(KeyAction::Down)),
        ("tablet", mouse(MouseAction::Press, left, 22.)),
        ("phone", mouse(MouseAction::Move, left, 50.)),
        ("phone", mouse(MouseAction::Release, left, 50.)),
        ("phone", key(KeyAction::Up)),
        ("tablet", mouse(MouseAction::Release, left, 23.)),
        ("tablet", key(KeyAction::Up)),
        ("tablet", end.clone()),
    ] {
        computer.say(id, ToScreen::Input { input }).await;
    }
    let mut played = Vec::new();
    loop {
        let input = computer
            .next(|said| match said {
                ToHelper::Input { input } => Some(input),
                _ => None,
            })
            .await;
        if input == end {
            break;
        }
        played.push(input);
    }
    assert_eq!(
        played,
        [
            key(KeyAction::Down),
            mouse(MouseAction::Press, left, 11.),
            mouse(MouseAction::Release, left, 11.),
            key(KeyAction::Up),
            key(KeyAction::Down),
            mouse(MouseAction::Press, left, 22.),
            mouse(MouseAction::Release, left, 23.),
            key(KeyAction::Up),
        ]
    );
}

#[tokio::test]
async fn a_viewer_that_goes_while_holding_a_button_and_a_key_lets_go_of_both() {
    let mut computer = Computer::start().await;
    computer
        .watch("laptop", view(1440, 900, 2.0), Vec::new(), true)
        .await;
    let command = Input::Key {
        action: KeyAction::Down,
        key: "Meta".to_owned(),
        code: "MetaLeft".to_owned(),
        text: None,
        key_code: 91,
        modifiers: 4,
    };
    let press = Input::Mouse {
        action: MouseAction::Press,
        x: 10.0,
        y: 20.0,
        button: MouseButton::Left,
        clicks: 1,
        delta_x: 0.0,
        delta_y: 0.0,
        modifiers: 4,
    };
    for input in [command, press] {
        computer.say("laptop", ToScreen::Input { input }).await;
    }
    computer.leave("laptop").await;
    let mut played = Vec::new();
    while played.len() < 4 {
        played.push(
            computer
                .next(|said| match said {
                    ToHelper::Input { input } => Some(input),
                    _ => None,
                })
                .await,
        );
    }
    assert_eq!(
        played[2..],
        [
            Input::Mouse {
                action: MouseAction::Release,
                x: 10.0,
                y: 20.0,
                button: MouseButton::Left,
                clicks: 1,
                delta_x: 0.0,
                delta_y: 0.0,
                modifiers: 0,
            },
            Input::Key {
                action: KeyAction::Up,
                key: "Meta".to_owned(),
                code: "MetaLeft".to_owned(),
                text: None,
                key_code: 91,
                modifiers: 0,
            },
        ]
    );
}

fn view(width: u32, height: u32, scale: f32) -> Size {
    Size {
        width,
        height,
        scale,
    }
}
