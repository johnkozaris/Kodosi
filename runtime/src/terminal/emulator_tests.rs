use std::path::PathBuf;

use super::{SessionTerminal, TerminalLook, parse_cwd};

fn reported(raw: &str) -> Option<PathBuf> {
    parse_cwd(raw.as_bytes())
}

#[test]
fn a_report_that_is_no_folder_of_this_host_leaves_the_folder_alone() {
    let foreign: &[&str] = if cfg!(windows) {
        &["/home/ada", "file://pc/C%3A%20Users%20ada"]
    } else {
        &[r"C:\Users\ada"]
    };
    for raw in [
        "",
        "\"\"",
        "project",
        r#""C:\Users\ada"#,
        "file://pc/home/ada\u{7}",
        "file://pc/home/%ZZ",
        "file://pc",
    ]
    .iter()
    .chain(foreign)
    {
        assert_eq!(reported(raw), None, "{raw:?}");
    }
    assert_eq!(reported(&format!("/{}", "a".repeat(4096))), None);
}

#[test]
fn a_history_too_large_for_one_snapshot_still_gives_the_screen() {
    let mut terminal = SessionTerminal::new(100, 1024, TerminalLook::Dark).expect("terminal");
    let line = format!("{}\r\n", "\u{754c}".repeat(512));
    for _ in 0..1200 {
        terminal.process_output(line.as_bytes()).expect("output");
    }
    assert_eq!(
        terminal
            .terminal
            .snapshot(crate::terminal::snapshot_limits(u64::MAX)),
        Err(ghostty_vt::Error::LimitExceeded)
    );

    let checkpoint = terminal.checkpoint(true, u64::MAX).expect("checkpoint");

    assert_eq!(
        checkpoint.snapshot(),
        terminal
            .terminal
            .visible_snapshot(crate::terminal::snapshot_limits(u64::MAX))
            .expect("visible")
    );
}
