use screen::link::Notice;
use stream::viewer::KeyAction;

use super::*;
use crate::common::Permitted;

const WIDE: f64 = 400.0;

#[derive(Default)]
struct Fake {
    away: Option<Away>,
    sources: Sources,
    played: Vec<Input>,
    reading: Option<u64>,
}

impl Desktop for Fake {
    type Capture = ();
    type Place = ();

    fn access(&self) -> Access {
        Access {
            screen: true,
            input: true,
        }
    }
    fn away(&self) -> Option<Away> {
        self.away
    }
    fn wake(&mut self) {}
    async fn look(&mut self, _: bool) {}
    fn sources(&self) -> Option<&Sources> {
        Some(&self.sources)
    }
    fn permitted(&self) -> Permitted {
        Box::new(|| true)
    }
    async fn start(
        &mut self,
        _: link::Capture,
        _: Option<&Window>,
        _: Arc<Frames>,
    ) -> Result<(), String> {
        Ok(())
    }
    async fn update(
        &mut self,
        (): &mut (),
        _: link::Capture,
        _: Option<&Window>,
    ) -> Result<bool, String> {
        Ok(true)
    }
    async fn stop(&mut self, (): ()) {}
    #[cfg(target_os = "linux")]
    fn redraw(&self, (): &()) {}
    async fn reach(&mut self, (): &mut (), _: &Input, _: bool, _: bool) -> Option<()> {
        Some(())
    }
    async fn raise(&mut self, _: WindowId) -> bool {
        false
    }
    async fn play(&mut self, (): &mut (), input: Input, (): (), _: bool) -> bool {
        self.played.push(input);
        true
    }
    async fn let_go(&mut self, (): &mut ()) {}
    async fn listen(&mut self, _: bool, _: Option<WindowId>) {}
    async fn holds(&mut self, _: WindowId) -> bool {
        true
    }
    async fn copies(&mut self, reading: Option<u64>) {
        self.reading = reading;
    }
    async fn put(&mut self, _: String) -> bool {
        true
    }
    fn notice(&mut self, _: Option<Notice>) {}
}

fn window(id: u32) -> Window {
    Window {
        id,
        native: id.into(),
        pid: 7,
        x: 0.0,
        y: 0.0,
        app: "Editor".into(),
        title: "Letter".into(),
        width: WIDE,
        height: WIDE,
        scale: 1.0,
    }
}

async fn session() -> (Session<Fake>, mpsc::Receiver<Bytes>) {
    let (say, said) = mpsc::channel(64);
    let desktop = Fake {
        sources: Sources {
            displays: Vec::new(),
            windows: vec![window(1), window(2)],
        },
        ..Fake::default()
    };
    let mut session = Session::new(desktop, say, mpsc::unbounded_channel().0);
    session.look().await;
    (session, said)
}

async fn show(session: &mut Session<Fake>) {
    let capture = ToHelper::Capture(link::Capture {
        generation: 1,
        source: Source::Window { id: 1 },
        size: (WIDE, WIDE),
        region: None,
        width: 400,
        height: 400,
        settings: stream::Settings {
            format: stream::Format {
                codec: stream::Codec::H264,
                anchors: false,
                detail: false,
            },
            bitrate: 1_000_000,
            pace: stream::Pace::Watching,
        },
    });
    assert!(session.hear(capture).await && session.capture.is_some());
}

#[tokio::test]
async fn only_the_named_writer_types_into_a_held_window_until_anyone_takes_it_back() {
    let (mut session, _said) = session().await;
    let fence = |serial, id| ToHelper::Fence {
        serial,
        target: Some(window(id).identity()),
        writing: true,
    };
    let input = || Input::Text { text: "a".into() };
    let types = |serial| ToHelper::WindowInput {
        serial,
        input: input(),
    };
    assert!(session.hear(fence(1, 1)).await);
    show(&mut session).await;
    session.hear(ToHelper::Input { input: input() }).await;
    session.hear(types(0)).await;
    assert!(session.desktop.played.is_empty());
    session.hear(types(1)).await;
    assert_eq!(session.desktop.played.len(), 1);
    session.happened(Event::Interrupted).await;
    session.hear(types(1)).await;
    assert_eq!(session.desktop.played.len(), 1, "after the person");
    assert!(session.hear(fence(2, 1)).await);
    session.desktop.away = Some(Away::Locked);
    session.look().await;
    assert!(session.capture.is_none());
    session.desktop.away = None;
    session.look().await;
    show(&mut session).await;
    session.hear(types(2)).await;
    assert_eq!(session.desktop.played.len(), 1, "after a lock");
    assert!(!session.hear(fence(3, 2)).await, "a second window");
}

#[tokio::test]
async fn a_copy_leaves_only_from_the_present_capture_and_after_the_last_paste() {
    let (mut session, mut said) = session().await;
    show(&mut session).await;
    let copied = |reading: Option<u64>| Event::Copied {
        reading: reading.unwrap(),
        text: "secret".into(),
    };
    let before = session.desktop.reading;
    session
        .hear(ToHelper::Paste {
            text: "mine".into(),
        })
        .await;
    assert!(matches!(
        session.desktop.played.as_slice(),
        [
            Input::Key {
                action: KeyAction::Down,
                ..
            },
            Input::Key {
                action: KeyAction::Up,
                ..
            }
        ]
    ));
    while said.try_recv().is_ok() {}
    session.happened(copied(before)).await;
    assert!(said.try_recv().is_err(), "read before the paste");
    let reading = session.desktop.reading;
    session.happened(copied(reading)).await;
    assert!(said.try_recv().is_ok());
    session.desktop.away = Some(Away::Locked);
    session.happened(copied(reading)).await;
    assert!(said.try_recv().is_err(), "after a lock");
    session.hear(ToHelper::Stop).await;
    assert_eq!(session.desktop.reading, None);
}
