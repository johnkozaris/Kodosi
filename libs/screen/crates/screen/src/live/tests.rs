use bytes::Bytes;
use serde_json::{Value, json};
use stream::{
    Codec, Encoded, FrameKind, Viewing,
    pipe::Steps,
    viewer::{self, Frame, Input, KeyAction, MouseAction, MouseButton, Viewer},
};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};

use super::*;
use crate::link::{Display, Message, Window, WindowId};

type Pipe = pipe::Pipe<Live>;

const DISPLAY: Display = Display {
    id: 1,
    width: 1512.0,
    height: 982.0,
    scale: 2.0,
};
const ALL: Access = Access {
    screen: true,
    input: true,
};

/// The helper's side of a screen that runs.
struct Computer {
    helper: DuplexStream,
    steps: Steps<Live>,
    owner: watch::Sender<Option<String>>,
}

impl Computer {
    async fn new() -> Self {
        let (host, helper) = tokio::io::duplex(1 << 20);
        let (reader, writer) = tokio::io::split(host);
        let started = Started {
            reader: Box::new(reader),
            writer: Box::new(writer),
            child: None,
            #[cfg(target_os = "linux")]
            showing: None,
            encodable: vec![Codec::H264],
            largest: (4096, 2304),
            access: ALL,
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
        let mine = Some("maya".to_owned());
        let (owner, owners) = watch::channel(mine.clone());
        let (live, reader) = Live::new(started, Wanted::Screen, calls, mine);
        let (steps, taken) = Steps::new(16);
        tokio::spawn(live.run(reader, taken, owners));
        let mut computer = Self {
            helper,
            steps,
            owner,
        };
        computer.list(Vec::new()).await;
        computer
    }

    async fn list(&mut self, windows: Vec<Window>) {
        let sources = Sources {
            displays: vec![DISPLAY],
            windows,
        };
        self.tell(FromHelper::Sources { sources }).await;
    }

    async fn tell(&mut self, said: FromHelper) {
        self.helper.write_all(&link::json(&said)).await.unwrap();
    }

    async fn picture(&mut self, generation: u64, data: &'static [u8]) {
        let picture = Encoded {
            codec: Codec::H264,
            kind: FrameKind::Key,
            size: [320, 200],
            detail: None,
            mark: None,
            region: None,
            data: Bytes::from_static(data),
        };
        let message = link::frame(generation, &picture);
        self.helper.write_all(&message).await.unwrap();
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

    async fn capture(&mut self) -> (u64, Source) {
        self.next(|said| match said {
            ToHelper::Capture(capture) => Some((capture.generation, capture.source)),
            _ => None,
        })
        .await
    }

    /// What someone typed, clicked or pasted next.
    async fn played(&mut self) -> Input {
        self.next(|said| match said {
            ToHelper::Input { input } => Some(input),
            ToHelper::Paste { text } => Some(Input::Text { text }),
            _ => None,
        })
        .await
    }

    async fn join(&self, id: &str, window: Option<u64>) -> Option<Pipe> {
        let viewer = Viewer {
            id: id.to_owned(),
            person: "ana".to_owned(),
            name: "Ana".to_owned(),
            local: false,
        };
        let window = window.map(|binding| WindowViewer {
            binding,
            begin_input: Box::new(|generation| generation == 2),
        });
        let (pipe, place) = Pipe::new(viewer, self.steps.clone());
        let joined = self.steps.ask(move |live| live.join(place, window)).await;
        (joined == Some(true)).then_some(pipe)
    }

    async fn watch(&self, id: &str, window: Option<u64>, opened: bool) -> Pipe {
        let pipe = self.join(id, window).await.unwrap();
        let watch = ToScreen::Watch {
            size: Size {
                width: 720,
                height: 480,
                scale: 1.0,
            },
            viewing: Viewing::default(),
            opened,
            command_key: false,
        };
        assert!(pipe.send(watch).await);
        pipe
    }

    async fn bind(
        &self,
        target: Option<WindowId>,
        generation: u64,
        writer: Option<&str>,
    ) -> oneshot::Receiver<bool> {
        let (reply, agreed) = oneshot::channel();
        let wish = Bind {
            id: 7,
            target,
            generation,
            writer: writer.map(str::to_owned),
            operator: None,
        };
        self.steps.tell(move |live| live.bind(wish, reply)).await;
        agreed
    }

    /// The change that the helper is asked for, and whether someone may type then.
    async fn fence(&mut self) -> (u64, Option<WindowId>, bool) {
        self.next(|said| match said {
            ToHelper::Fence {
                serial,
                target,
                writing,
            } => Some((serial, target, writing)),
            ToHelper::Input { .. } | ToHelper::Paste { .. } | ToHelper::WindowInput { .. } => {
                panic!("nobody may type in the window yet")
            }
            _ => None,
        })
        .await
    }

    async fn agree(&mut self, serial: u64) {
        let accepted = true;
        self.tell(FromHelper::Fenced { serial, accepted }).await;
    }

    async fn settled(&self) {
        self.steps.ask(|_| ()).await.unwrap();
    }
}

async fn play(pipe: &Pipe, input: Input) {
    assert!(pipe.send(ToScreen::Input { input }).await);
}

/// The next picture, or the next state that has what the test waits for.
async fn news(pipe: &mut Pipe, wanted: impl Fn(&Value) -> bool) -> Result<Value, Frame> {
    loop {
        let message = pipe.receive().await.unwrap();
        if let Some(frame) = Frame::decode(&message) {
            return Err(frame);
        }
        if let Some(state) = viewer::from_json::<Value>(&message)
            && wanted(&state)
        {
            return Ok(state);
        }
    }
}

async fn state(pipe: &mut Pipe, wanted: impl Fn(&Value) -> bool) -> Value {
    news(pipe, wanted).await.expect("no picture before it")
}

fn shift(action: KeyAction) -> Input {
    Input::Key {
        action,
        key: "Shift".into(),
        code: "ShiftLeft".into(),
        text: None,
        modifiers: 0,
    }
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

fn text(text: &str) -> Input {
    Input::Text { text: text.into() }
}

use KeyAction::{Down, Up};
use MouseAction::{Move, Press, Release};
use MouseButton::Left;

#[tokio::test]
async fn another_account_that_signs_in_ends_the_screen_of_the_last_one() {
    let mut computer = Computer::new().await;
    let mut phone = computer.watch("phone", None, true).await;
    computer.capture().await;
    computer.owner.send_replace(Some("ana".to_owned()));
    computer
        .next(|said| matches!(said, ToHelper::Quit).then_some(()))
        .await;
    while phone.receive().await.is_some() {}
}

#[tokio::test(start_paused = true)]
async fn a_lock_lets_go_of_everything_and_nothing_from_before_it_comes_later() {
    let mut computer = Computer::new().await;
    let mut phone = computer.watch("phone", None, true).await;
    let (old, _) = computer.capture().await;
    play(&phone, shift(Down)).await;
    assert_eq!(computer.played().await, shift(Down));
    computer.picture(old, b"unread").await;
    let away = |away| FromHelper::Away { away };
    computer.tell(away(Some(Away::Locked))).await;
    let let_go = |said| match said {
        ToHelper::Input { input } => Some(Some(input)),
        ToHelper::Stop => Some(None),
        _ => None,
    };
    assert_eq!(computer.next(let_go).await, Some(shift(Up)));
    assert_eq!(computer.next(let_go).await, None);
    let locked = state(&mut phone, |state| state["away"] == "locked").await;
    assert!(locked["pointer"].is_null());

    play(&phone, text("typed at the lock screen")).await;
    let paste = ToScreen::Paste {
        text: "pasted at the lock screen".into(),
    };
    assert!(phone.send(paste).await);
    let pointer = |generation, x| FromHelper::Pointer {
        generation,
        pointer: Some(Pointer {
            x,
            y: 12.,
            shape: 1,
        }),
    };
    let copied = |generation, text: &str| FromHelper::Copied {
        generation,
        text: text.into(),
    };
    computer.picture(old, b"late").await;
    computer.tell(copied(old, "late")).await;
    computer.tell(away(None)).await;
    let (new, _) = computer.capture().await;
    assert_ne!(old, new);
    computer.picture(old, b"later").await;
    computer.tell(copied(old, "later")).await;
    computer.tell(pointer(old, 1.)).await;
    computer.picture(new, b"new").await;
    computer.tell(pointer(new, 2.)).await;
    computer.tell(copied(new, "current")).await;
    let mut pictures = Vec::new();
    let current = loop {
        match news(&mut phone, |state| state.get("copied").is_some()).await {
            Ok(state) => break state,
            Err(frame) => pictures.push(frame.picture.data),
        }
    };
    assert_eq!(current["copied"], "current");
    assert_eq!(current["pointer"]["x"], 2.);
    if pictures.is_empty() {
        let frame = news(&mut phone, |_| false).await.unwrap_err();
        pictures.push(frame.picture.data);
    }
    assert_eq!(pictures, [b"new".as_slice()]);
    play(&phone, text("done")).await;
    assert_eq!(computer.played().await, text("done"));
}

#[tokio::test(start_paused = true)]
async fn copied_text_goes_only_to_the_viewer_in_control_of_the_same_screen() {
    let mut computer = Computer::new().await;
    let mut phone = computer.watch("phone", None, true).await;
    let (generation, _) = computer.capture().await;
    let mut laptop = computer.watch("laptop", None, false).await;
    computer.settled().await;
    let text = "secret".to_owned();
    computer.tell(FromHelper::Copied { generation, text }).await;
    let copied = |state: &Value| state.get("copied").is_some();
    assert_eq!(state(&mut phone, copied).await["copied"], "secret");
    let watching = state(&mut laptop, |_| true).await;
    assert!(watching["control"] == false && !copied(&watching));

    let earlier = || State {
        control: true,
        source: Some(Source::Display { id: 1 }),
        access: ALL,
        copied: Some("copied".into()),
        ..State::default()
    };
    let next = || State {
        copied: None,
        ..earlier()
    };
    assert_eq!(next().after(earlier()).copied.as_deref(), Some("copied"));
    for other in [
        State {
            control: false,
            ..next()
        },
        State {
            away: Some(Away::Locked),
            ..next()
        },
        State {
            access: Access::default(),
            ..next()
        },
        State {
            source: Some(Source::Display { id: 2 }),
            ..next()
        },
    ] {
        assert_eq!(other.after(earlier()).copied, None);
    }
}

#[tokio::test]
async fn an_older_pipe_has_no_say_and_text_that_no_clipboard_takes_is_refused() {
    let mut computer = Computer::new().await;
    let older = computer.watch("phone", None, true).await;
    let phone = computer.watch("phone", None, true).await;
    let paste = |text: String| ToScreen::Paste { text };
    assert!(older.send(paste("stale".into())).await);
    play(&older, text("stale")).await;
    drop(older);
    for text in [
        String::new(),
        "cut\0here".to_owned(),
        "é".repeat(MOST_CLIPBOARD / 2 + 1),
    ] {
        assert!(phone.send(paste(text)).await);
    }
    let current = "é".repeat(MOST_CLIPBOARD / 2);
    let message = viewer::json(&json!({"type": "paste", "text": current}));
    assert!(phone.send(viewer::from_json(&message).unwrap()).await);
    assert_eq!(computer.played().await, text(&current));
}

#[tokio::test]
async fn the_pointer_only_passes_between_clicks_and_never_in_a_drag() {
    let (mut helper, writer) = tokio::io::duplex(4096);
    let mut line = Line::new(Box::new(writer), None);
    let none = MouseButton::None;
    let inputs = [
        (mouse(Move, none, 1.0), true),
        (mouse(Move, none, 2.0), true),
        (mouse(Press, Left, 2.0), false),
        (mouse(Move, none, 3.0), false),
        (mouse(Move, none, 4.0), false),
        (mouse(Release, Left, 4.0), false),
    ];
    for (input, passes) in inputs.clone() {
        line.say(ToHelper::Input { input }, passes);
    }
    line.end().await;
    let mut written = Vec::new();
    helper.read_to_end(&mut written).await.unwrap();
    let expected = inputs.into_iter().skip(1).flat_map(|(input, _)| {
        let message = link::json(&ToHelper::Input { input });
        message.to_vec()
    });
    assert_eq!(written, expected.collect::<Vec<_>>());
}

#[tokio::test(start_paused = true)]
async fn who_loses_control_leaves_nothing_held_and_cannot_end_what_the_next_one_holds() {
    let mut computer = Computer::new().await;
    let phone = computer.watch("phone", None, true).await;
    computer.capture().await;
    let tablet = computer.watch("tablet", None, false).await;
    for (viewer, input) in [
        (&phone, shift(Down)),
        (&phone, mouse(Press, Left, 11.)),
        (&tablet, mouse(Move, MouseButton::None, 99.)),
        (&tablet, shift(Down)),
        (&tablet, mouse(Press, Left, 22.)),
        (&phone, mouse(Move, Left, 50.)),
        (&phone, mouse(Release, Left, 50.)),
        (&phone, shift(Up)),
    ] {
        play(viewer, input).await;
    }
    drop(tablet);
    play(&phone, text("done")).await;
    for expected in [
        shift(Down),
        mouse(Press, Left, 11.),
        mouse(Release, Left, 11.),
        shift(Up),
        shift(Down),
        mouse(Press, Left, 22.),
        mouse(Release, Left, 22.),
        shift(Up),
        text("done"),
    ] {
        assert_eq!(computer.played().await, expected);
    }
}

fn editor(id: u32) -> Window {
    Window {
        id,
        pid: 52,
        native: 0x1_0000_0000 + u64::from(id),
        app: "Editor".into(),
        title: "Untitled".into(),
        x: 100.,
        y: 160.,
        width: 720.,
        height: 480.,
        scale: 1.,
    }
}

#[tokio::test(start_paused = true)]
async fn a_held_window_takes_input_only_from_its_writer_after_a_fresh_picture() {
    let mut computer = Computer::new().await;
    let mut window = editor(33);
    let target = Some(window.identity());
    computer.list(vec![window.clone()]).await;
    let mut catalog = (computer.steps.ask(|live| live.catalog.subscribe()).await).unwrap();
    catalog.wait_for(|c| !c.windows.is_empty()).await.unwrap();
    let press = mouse(Press, Left, 15.);
    let release = mouse(Release, Left, 15.);
    let gesture = |generation, input| ToScreen::WindowInput { generation, input };
    let shown = |frame| ToScreen::Receipt(Receipt::Ack { frame });

    let agreed = computer.bind(target, 1, None).await;
    let (serial, held, writing) = computer.fence().await;
    assert_eq!((held, writing), (target, false));
    computer.agree(serial).await;
    assert!(agreed.await.unwrap());
    let mut phone = computer.watch("phone", Some(7), true).await;
    let mut tablet = computer.watch("tablet", Some(7), true).await;
    catalog.wait_for(|c| c.watchers.len() == 2).await.unwrap();
    let (capture, source) = computer.capture().await;
    assert_eq!(source, Source::Window { id: 33 });
    computer.picture(capture, b"before").await;
    let before = news(&mut phone, |_| false).await.unwrap_err().id;
    for said in [
        shown(before),
        ToScreen::Paste {
            text: "private".into(),
        },
        ToScreen::Input {
            input: text("not permitted"),
        },
        ToScreen::Show {
            source: Source::Display { id: 1 },
        },
        // This asks for the window, and waits until it is there.
        gesture(2, press.clone()),
    ] {
        assert!(phone.send(said).await);
    }

    let agreed = computer.bind(target, 2, Some("phone")).await;
    let (serial, held, writing) = computer.fence().await;
    assert_eq!((held, writing), (target, true));
    assert!(phone.send(gesture(2, release.clone())).await);
    computer.agree(serial).await;
    assert!(agreed.await.unwrap());
    let writer = state(&mut phone, |state| state["generation"] == 2).await;
    assert_eq!(writer["control"], true);
    let nothing = json!({"displays": [], "windows": []});
    assert!(
        writer
            .get("sources")
            .is_none_or(|listed| *listed == nothing)
    );
    let spectator = |state: &Value| state.get("access").is_some();
    while let Err(_picture) = news(&mut tablet, spectator).await {}
    assert!(phone.send(shown(before)).await);
    let early = text("before the writer saw it");
    assert!(phone.send(gesture(2, early)).await);
    computer.settled().await;
    assert!(catalog.borrow().last_input.is_none());
    computer.picture(capture, b"after").await;
    let after = news(&mut phone, |_| false).await.unwrap_err().id;
    for (viewer, said) in [
        (&phone, shown(after)),
        (&phone, shown(after)),
        (&tablet, gesture(2, text("spectator"))),
        (&phone, gesture(1, text("old"))),
        (&phone, gesture(2, text("permitted"))),
        (&phone, gesture(2, mouse(Press, Left, 9000.))),
    ] {
        assert!(viewer.send(said).await);
    }
    for expected in [press, release, text("permitted"), mouse(Press, Left, 719.)] {
        let (sent, input) = computer
            .next(|said| match said {
                ToHelper::WindowInput { serial, input } => Some((serial, input)),
                ToHelper::Input { .. } | ToHelper::Paste { .. } => panic!("outside of the window"),
                _ => None,
            })
            .await;
        assert_eq!((sent, input), (serial, expected));
    }

    drop(phone);
    catalog.wait_for(|c| c.interruption > 0).await.unwrap();
    catalog.wait_for(|c| c.watchers.len() == 1).await.unwrap();
    assert_eq!(catalog.borrow().physical, 0);
    window.pid += 1;
    computer.list(vec![window]).await;
    computer
        .next(|said| match said {
            ToHelper::Capture(capture) if matches!(capture.source, Source::Display { .. }) => {
                panic!("it shows the screen when the window is gone")
            }
            ToHelper::Quit => Some(()),
            _ => None,
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_window_is_given_back_before_anyone_watches_another() {
    let mut computer = Computer::new().await;
    let (first, second) = (editor(1), editor(2));
    let targets = [first.identity(), second.identity()].map(Some);
    computer.list(vec![first, second]).await;
    let mut catalog = (computer.steps.ask(|live| live.catalog.subscribe()).await).unwrap();
    catalog.wait_for(|c| c.windows.len() == 2).await.unwrap();
    for target in [targets[0], None, targets[1]] {
        let agreed = computer.bind(target, 1, None).await;
        let (serial, held, _) = computer.fence().await;
        assert_eq!(held, target);
        if target.is_none() {
            assert!(computer.join("late", Some(7)).await.is_none());
            assert!(catalog.borrow().watchers.is_empty());
        }
        computer.agree(serial).await;
        assert!(agreed.await.unwrap());
        if let Some(window) = target {
            assert!(computer.join("desk", None).await.is_none());
            let _phone = computer.watch("phone", Some(7), true).await;
            let (_, source) = computer.capture().await;
            assert_eq!(source, Source::Window { id: window.id });
        }
    }
}
