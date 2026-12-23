use ghostty_vt_sys::GhosttyFormatterFormat_GHOSTTY_FORMATTER_FORMAT_VT;

use crate::{
    Effect, Error, Limits, ProgramStatus, ProgramStatusKind, ProgramStatusState, SnapshotLimits,
    Terminal, TerminalPolicy, TerminalState,
    format::Format,
    snapshot::{ENVELOPE, IMAGE_PIXELS_TAG, RECORD_HEADER_BYTES, record_header},
};

const UNLIMITED: SnapshotLimits = SnapshotLimits {
    text_bytes: usize::MAX,
    total_bytes: usize::MAX,
    image_data_bytes: u64::MAX,
};

fn new(cols: u16, rows: u16) -> Terminal {
    Terminal::new(cols, rows, TerminalPolicy::default()).expect("terminal")
}

fn restore(snapshot: &[u8]) -> Result<Terminal, Error> {
    Terminal::from_snapshot(snapshot, TerminalPolicy::default())
}

fn appearance(terminal: &mut Terminal) -> (Vec<u8>, TerminalState) {
    let shown = terminal
        .format(&Format {
            emit: GhosttyFormatterFormat_GHOSTTY_FORMATTER_FORMAT_VT,
            unwrap: false,
            trim: false,
            extras: 0xfff,
            screen_only: false,
        })
        .expect("format");
    (shown, terminal.state().expect("state"))
}

fn assert_snapshot_suffix_parity(cols: u16, rows: u16, prefix: &[u8], suffix: &[u8]) {
    let mut source = new(cols, rows);
    source.write(prefix).expect("source prefix");
    let snapshot = source.snapshot(UNLIMITED).expect("snapshot");

    let mut restored = restore(&snapshot).expect("restore");
    source.write(suffix).expect("source suffix");
    restored.write(suffix).expect("restored suffix");

    assert_eq!(appearance(&mut restored), appearance(&mut source));
}

fn visible_parity(host_bytes: &[u8], suffix: &[u8]) {
    let mut host = new(20, 4);
    host.write(host_bytes).expect("host bytes");
    let visible = host.visible_snapshot(UNLIMITED).expect("visible");
    let mut viewer = restore(&visible).expect("viewer");
    host.write(suffix).expect("host suffix");
    viewer.write(suffix).expect("viewer suffix");
    assert_eq!(appearance(&mut viewer), appearance(&mut host));
}

#[test]
fn callback_panic_is_contained_and_reported_by_write() {
    let mut terminal = new(20, 4);
    terminal.callbacks.panic_next = true;

    assert_eq!(terminal.write(b"\x07"), Err(Error::CallbackRejected));
    assert_eq!(terminal.state(), Err(Error::CallbackRejected));
}

#[test]
fn program_status_reports_arrive_in_order_with_their_values() {
    let effects = new(20, 4)
        .write(
            b"\x1b]7501;state=blocked:kind=permission:progress=42:id=tasks/review:app=claude-code:title=UmV2aWV3:msg=QWxsb3c/\x07\
              \x1b]7501;state=working:kind=auth:progress=101\x07\
              \x1b]7501;state=dance\x07\
              \x1b]7501;state=idle:msg=bm8KbmV3bGluZQ==\x07\
              \x1b]7501;state=clear:id=tasks\x07",
        )
        .expect("write");
    let status = |state, id: &[u8]| ProgramStatus {
        state,
        kind: None,
        progress: None,
        id: id.to_vec(),
        app: Vec::new(),
        title: Vec::new(),
        message: Vec::new(),
    };
    assert_eq!(
        effects,
        [
            Effect::ProgramStatus(ProgramStatus {
                kind: Some(ProgramStatusKind::Permission),
                progress: Some(42),
                app: b"claude-code".to_vec(),
                title: b"Review".to_vec(),
                message: b"Allow?".to_vec(),
                ..status(ProgramStatusState::Blocked, b"tasks/review")
            }),
            Effect::ProgramStatus(status(ProgramStatusState::Working, b"")),
            Effect::ProgramStatus(status(ProgramStatusState::Clear, b"tasks")),
        ]
    );
}

#[test]
fn title_reports_and_clipboard_reads_never_reflect_into_pty_input() {
    let effects = new(20, 4)
        .write(b"\x1b]2;printf injected\\n\x07\x1b[21t\x1b]52;c;?\x07")
        .expect("queries");

    assert_eq!(
        effects,
        [Effect::Title(b"printf injected\\n".to_vec())],
        "title setting remains observable, but CSI 21t and OSC 52 reads stay silent"
    );
}

#[test]
fn primary_history_leaves_the_alternate_screen_and_wraps_again_at_another_width() {
    let mut host = new(10, 3);
    host.write(b"\x1b[31mred\x1b[0m and a long line\r\nsecond\r\nthird\r\nfourth\r\n")
        .expect("output");
    host.write(b"\x1b[?1049hfull screen").expect("full screen");

    let history = host.primary_history().expect("history");
    let mut replay = new(30, 3);
    replay.write(&history).expect("replay");

    assert_eq!(
        replay.text(true).expect("text"),
        "red and a long line\nsecond\nthird\nfourth"
    );
    assert!(String::from_utf8_lossy(&history).contains("\x1b[38;5;1mred"));
}

#[test]
fn a_visible_snapshot_gives_the_exact_rows_modes_and_cursor_of_both_screens() {
    let mut history = Vec::new();
    for line in 0..300 {
        history.extend_from_slice(format!("history line {line}\r\n").as_bytes());
    }
    let plain = [&history[..], b"one\r\ntwo \x1b[1;32mgreen\x1b[0m\r\n$ top"].concat();
    let full_screen = [&plain[..], b"\x1b[?1049h\x1b[2;3Hfull \x1b[7mscreen"].concat();
    let wrapped = [
        &history[..],
        &b"0123456789".repeat(9)[..],
        b"\x1b[?2004h\x1b[2;3r",
    ]
    .concat();
    for host in [&plain[..], &full_screen[..], &wrapped[..]] {
        for suffix in [
            &b""[..],
            b"Z\r\nnext \x1b[4mline\x1b[0m\ttab",
            b"\x1b[?1049l",
            b"\x1b[?1049l\r\n$ next\r\nmore\r\nlines\r\nscroll",
        ] {
            visible_parity(host, suffix);
        }
    }
}

#[test]
fn a_snapshot_keeps_the_pending_wrap_the_saved_cursor_and_unfinished_input() {
    assert_snapshot_suffix_parity(8, 3, b"12345678\x1b7", b"\x1b8Z");
    assert_snapshot_suffix_parity(100, 30, &vec![b'x'; 110_000], b"\r\nafter");

    let mut source = new(20, 4);
    source.write(b"before\x1b]2;half").expect("source");
    let mut restored = restore(&source.snapshot(UNLIMITED).expect("snapshot")).expect("restore");
    let effects = restored.write(b" title\x07after").expect("finish title");
    source.write(b" title\x07after").expect("source finish");
    assert!(effects.contains(&Effect::Title(b"half title".to_vec())));
    assert_eq!(restored.snapshot(UNLIMITED), source.snapshot(UNLIMITED));
}

fn limits(scrollback_bytes: usize, scrollback_lines: usize) -> Limits {
    Limits {
        continuation_bytes: 1024 * 1024,
        scrollback_bytes,
        scrollback_lines,
        image_bytes: 1024 * 1024,
    }
}

fn with_history() -> Terminal {
    let mut terminal = Terminal::open(20, 4, limits(8 * 1024 * 1024, 10_000)).expect("terminal");
    for line in 0..400 {
        terminal
            .write(format!("history line {line}\r\n").as_bytes())
            .expect("history");
    }
    terminal
}

#[test]
fn a_snapshot_that_keeps_more_history_than_allowed_is_refused_before_decoding() {
    let full = with_history().snapshot(UNLIMITED).expect("snapshot");
    let mut unbounded = Terminal::open(20, 4, limits(usize::MAX, usize::MAX)).expect("terminal");
    unbounded.write(b"history").expect("history");
    let unbounded = unbounded.snapshot(UNLIMITED).expect("snapshot");

    for (snapshot, bytes, lines) in [
        (&full, 8 * 1024 * 1024 - 1, 10_000),
        (&full, 8 * 1024 * 1024, 9_999),
        (&unbounded, usize::MAX - 1, usize::MAX - 1),
    ] {
        assert_eq!(
            Terminal::restore(snapshot, limits(bytes, lines)).err(),
            Some(Error::LimitExceeded)
        );
    }
    assert!(Terminal::restore(&full, limits(8 * 1024 * 1024, 10_000)).is_ok());
}

#[test]
fn a_damaged_cut_or_extended_snapshot_is_refused() {
    let mut source = with_history();
    let full = source.snapshot(UNLIMITED).expect("snapshot");
    let visible = source.visible_snapshot(UNLIMITED).expect("visible");
    let mut damaged = full.clone();
    damaged[visible.len() / 2] ^= 0x40;
    let mut extended = full.clone();
    extended.push(0);

    for input in [
        &[][..],
        &damaged[..],
        &extended[..],
        &full[..visible.len() - 1],
        &full[..=visible.len()],
        &full[..full.len() - 1],
    ] {
        assert_eq!(
            Terminal::restore(input, limits(8 * 1024 * 1024, 10_000)).err(),
            Some(Error::InvalidValue)
        );
    }
}

const IMAGE: &[u8] = b"\x1b_Ga=T,f=32,s=1,v=1,i=7;AQIDBA==\x1b\\";
const PLACE_IMAGE_AGAIN: &[u8] = b"\x1b_Ga=p,i=7\x1b\\";

fn pixel_bytes(snapshot: &[u8]) -> usize {
    let mut rest = snapshot.strip_prefix(ENVELOPE).expect("envelope");
    let mut bytes = 0;
    while !rest.is_empty() {
        let (tag, payload) = record_header(rest);
        let record = RECORD_HEADER_BYTES + payload;
        if tag == IMAGE_PIXELS_TAG {
            bytes += record;
        }
        rest = &rest[record..];
    }
    bytes
}

#[test]
fn a_snapshot_keeps_images_and_their_pixels_within_the_limit() {
    let mut source = new(20, 4);
    source.resize(20, 4, 2, 4).expect("pixels");
    source.write(b"ab").expect("text");
    source.write(IMAGE).expect("image");
    let complete = source.snapshot(UNLIMITED).expect("snapshot");
    let without_pixels = source
        .snapshot(SnapshotLimits {
            image_data_bytes: 0,
            ..UNLIMITED
        })
        .expect("snapshot without pixels");
    let at_snapshot = source.state().expect("state");
    source.write(PLACE_IMAGE_AGAIN).expect("place again");
    let placed_again = source.state().expect("state");

    let pixels = pixel_bytes(&complete);
    assert!(pixels > 0);
    assert_eq!(without_pixels.len() + pixels, complete.len());
    assert_ne!(placed_again, at_snapshot);
    for snapshot in [complete, without_pixels] {
        let mut restored = restore(&snapshot).expect("restore");
        assert_eq!(restored.state().expect("state"), at_snapshot);
        restored.write(PLACE_IMAGE_AGAIN).expect("place again");
        assert_eq!(restored.state().expect("state"), placed_again);
    }
}
