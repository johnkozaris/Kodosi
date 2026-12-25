//! What a terminal showed before the host stopped, kept in a file until its session is back.

use std::{
    collections::HashSet,
    io::Read as _,
    path::{Path, PathBuf},
};

use uuid::Uuid;

const MOST_BYTES: usize = 1024 * 1024;

pub(in crate::runtime::computer) struct Screens(PathBuf);

impl Screens {
    pub(super) fn new(data_root: &Path) -> Self {
        Self(data_root.join("screens"))
    }

    pub(in crate::runtime::computer) fn file(&self, id: Uuid) -> PathBuf {
        self.0.join(id.to_string())
    }

    pub(super) fn keep(&self, id: Uuid, screen: &[u8]) {
        let screen = newest_lines(screen);
        if screen.is_empty() {
            return;
        }
        if let Err(error) = kodosi_os::fs::write_private(&self.file(id), screen) {
            tracing::warn!(%error, "could not save the screen of a terminal");
        }
    }

    /// Removes the screens of all other sessions.
    pub(super) fn keep_only(&self, sessions: &HashSet<Uuid>) {
        let files = std::fs::read_dir(&self.0).into_iter().flatten().flatten();
        for file in files {
            let name = file.file_name();
            let session = name.to_str().and_then(|name| Uuid::parse_str(name).ok());
            if session.is_none_or(|id| !sessions.contains(&id)) {
                drop(std::fs::remove_file(file.path()));
            }
        }
    }
}

fn newest_lines(screen: &[u8]) -> &[u8] {
    if screen.len() <= MOST_BYTES {
        return screen;
    }
    let start = screen.len() - MOST_BYTES;
    screen[start..]
        .windows(2)
        .position(|pair| pair == b"\r\n")
        .map_or(&[], |line| &screen[start + line + 2..])
}

/// What a session that comes back shows first, if it kept its last screen.
pub(in crate::runtime::computer) async fn earlier_screen(file: Option<PathBuf>) -> Vec<u8> {
    let Some(file) = file else {
        return Vec::new();
    };
    let reading = tokio::task::spawn_blocking(move || read_screen(&file));
    reading.await.unwrap_or_default()
}

/// The line between what a terminal showed before a start and its new prompt.
fn restored_line() -> Vec<u8> {
    let restored = text!("Restored").in_language(crate::text::language());
    format!("\x1b[2m{restored}\x1b[0m\r\n").into_bytes()
}

/// Every start adds that line and a prompt. Where nobody did anything since the last one they go
/// again, so they do not pile up.
fn take_back_idle_starts(screen: &mut Vec<u8>, line: &[u8]) {
    let ended = |mut shown: &[u8]| {
        while let Some(rest) = [&b"\x1b[0m"[..], b"\r\n"]
            .iter()
            .find_map(|end| shown.strip_suffix(*end))
        {
            shown = rest;
        }
        shown.len()
    };
    while let Some(at) = screen.windows(line.len()).rposition(|bytes| bytes == line) {
        let (before, after) = (&screen[..at], &screen[at + line.len()..]);
        let (before, after) = (&before[..ended(before)], &after[..ended(after)]);
        if after.is_empty() || !before.ends_with(after) {
            break;
        }
        let kept = before.len();
        screen.truncate(kept);
    }
}

fn read_screen(file: &Path) -> Vec<u8> {
    let mut screen = Vec::new();
    let read = std::fs::File::open(file)
        .and_then(|file| file.take(MOST_BYTES as u64 + 1).read_to_end(&mut screen));
    if read.is_err() || screen.is_empty() || screen.len() > MOST_BYTES {
        return Vec::new();
    }
    let line = restored_line();
    take_back_idle_starts(&mut screen, &line);
    screen.extend_from_slice(b"\x1b]8;;\x1b\\\x1b[0m\r\n");
    screen.extend_from_slice(&line);
    screen
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_without_work_leave_no_lines_and_work_stays_on_the_screen() {
        let line = String::from_utf8(restored_line()).unwrap();
        let prompt = "\x1b[0m\x1b[32mana\x1b[0m site % ";
        let worked = format!("{prompt}ls\r\n\x1b[0mshop.html\r\n{prompt}");
        let start = format!("\r\n\x1b[0m{line}{prompt}");
        let read = |shown: &str| {
            let mut screen = format!("{shown}\x1b[0m").into_bytes();
            take_back_idle_starts(&mut screen, line.as_bytes());
            String::from_utf8(screen).unwrap()
        };
        assert_eq!(read(&format!("{worked}{start}{start}{start}")), worked);
        for typed in ["make te", "ls\r\n\x1b[0mshop.html\r\n"] {
            let shown = format!("{worked}{start}{typed}");
            assert_eq!(read(&shown), format!("{shown}\x1b[0m"));
        }
    }
}
