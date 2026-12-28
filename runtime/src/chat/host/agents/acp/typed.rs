//! What a person writes in the terminal that the server of an agent runs in.

use std::io::{self, BufRead as _, Read as _};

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
            let mut line = Vec::new();
            while let Ok(1..) = input
                .by_ref()
                .take(MOST_LINE as u64 + 1)
                .read_until(b'\n', &mut line)
            {
                if line.ends_with(b"\n") {
                    let words = String::from_utf8_lossy(&line).trim().to_owned();
                    if !words.is_empty() && sender.blocking_send(words).is_err() {
                        break;
                    }
                } else if input.skip_until(b'\n').is_err() {
                    // The tail of an oversized line must never become a separate prompt.
                    break;
                }
                line.clear();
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
