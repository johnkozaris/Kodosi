//! What a person writes in the terminal that the server of an agent runs in.

use std::io::{self, Read as _};

use tokio::sync::mpsc;

use super::{MOST_LINE, MOST_WAITING};

/// Their lines, once the agent listens.
#[derive(Default)]
pub(super) struct Typed {
    lines: Option<mpsc::Receiver<String>>,
}

impl Typed {
    pub(super) fn listen(&mut self) {
        if self.listens() {
            return;
        }
        let (sender, lines) = mpsc::channel(MOST_WAITING);
        self.lines = Some(lines);
        std::thread::spawn(move || {
            let mut input = io::stdin().lock();
            let mut kept = Vec::new();
            let mut buffer = [0u8; 4096];
            while let Ok(count) = input.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                kept.extend_from_slice(&buffer[..count]);
                while let Some(end) = kept.iter().position(|byte| *byte == b'\n') {
                    let line = String::from_utf8_lossy(&kept[..end]).trim().to_owned();
                    kept.drain(..=end);
                    if !line.is_empty() && sender.blocking_send(line).is_err() {
                        return;
                    }
                }
                if kept.len() > MOST_LINE {
                    kept.clear();
                }
            }
        });
    }

    pub(super) async fn next(&mut self) -> Option<String> {
        match &mut self.lines {
            Some(lines) => lines.recv().await,
            None => std::future::pending().await,
        }
    }

    pub(super) const fn listens(&self) -> bool {
        self.lines.is_some()
    }
}
