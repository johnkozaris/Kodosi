//! What a person types in one view of a terminal, until the host has it.

use std::{collections::VecDeque, sync::Mutex};

use kodosi_runtime::terminal::TERMINAL_INPUT_MAX_BYTES;
use tokio::sync::Notify;

use super::{KODOSI_FFI_BUSY, MOST_BYTES, callbacks::lock, instance::Done};

/// How many parts the host gets before it confirms the first.
const MOST_UNCONFIRMED: usize = 16;

#[derive(Default)]
pub(super) struct Typing {
    line: Mutex<Line>,
    changed: Notify,
}

/// Each part is whole for the host, so that nobody types into the middle of a paste.
#[derive(Default)]
struct Line {
    waiting: VecDeque<Vec<u8>>,
    /// How long each part is that the host got and did not confirm.
    unconfirmed: VecDeque<usize>,
}

impl Typing {
    pub(super) fn put(&self, typed: &[u8]) -> Done {
        lock(&self.line).put(typed)?;
        self.changed.notify_one();
        Ok(())
    }

    /// The next part, as soon as the host can take it.
    pub(super) async fn next(&self) -> Vec<u8> {
        loop {
            if let Some(part) = lock(&self.line).next() {
                return part;
            }
            self.changed.notified().await;
        }
    }

    pub(super) fn confirmed(&self) {
        lock(&self.line).unconfirmed.pop_front();
        self.changed.notify_one();
    }
}

impl Line {
    fn put(&mut self, typed: &[u8]) -> Done {
        let waiting: usize = self.waiting.iter().map(Vec::len).sum();
        if waiting + typed.len() > MOST_BYTES {
            return Err(KODOSI_FFI_BUSY);
        }
        match self.waiting.back_mut() {
            Some(last) if last.len() + typed.len() <= TERMINAL_INPUT_MAX_BYTES => {
                last.extend_from_slice(typed);
            }
            _ => {
                let parts = typed.chunks(TERMINAL_INPUT_MAX_BYTES);
                self.waiting.extend(parts.map(<[u8]>::to_vec));
            }
        }
        Ok(())
    }

    fn next(&mut self) -> Option<Vec<u8>> {
        let size = self.waiting.front()?.len();
        let there: usize = self.unconfirmed.iter().sum();
        if self.unconfirmed.len() == MOST_UNCONFIRMED || there + size > TERMINAL_INPUT_MAX_BYTES {
            return None;
        }
        self.unconfirmed.push_back(size);
        self.waiting.pop_front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_host_gets_all_that_is_typed_in_order_and_each_paste_whole() {
        let mut line = Line::default();
        let mut typed = Vec::new();
        let mut got = Vec::new();
        let mut parts = Vec::new();
        for index in 0..200_u8 {
            let size = if index % 50 == 49 { 700_000 } else { 1 };
            let input = vec![index; size];
            assert_eq!(line.put(&input), Ok(()));
            typed.extend_from_slice(&input);
            while let Some(part) = line.next() {
                let there: usize = line.unconfirmed.iter().sum();
                assert!(there <= TERMINAL_INPUT_MAX_BYTES && line.unconfirmed.len() <= 16);
                got.extend_from_slice(&part);
                parts.push(part);
            }
        }
        while line.unconfirmed.pop_front().is_some() {
            while let Some(part) = line.next() {
                got.extend_from_slice(&part);
                parts.push(part);
            }
        }
        assert!(got == typed, "nothing is lost, repeated or moved");
        for paste in [49, 99, 149, 199] {
            let holding = parts.iter().filter(|part| part.contains(&paste));
            assert_eq!(holding.count(), 1);
        }
        assert_eq!(line.put(&vec![0; MOST_BYTES]), Ok(()));
        assert_eq!(line.put(b"\r"), Err(KODOSI_FFI_BUSY));
    }
}
