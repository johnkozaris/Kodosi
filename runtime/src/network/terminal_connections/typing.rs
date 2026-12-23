//! What this device types into a session of another computer, until the session has it.

use std::collections::VecDeque;

use bytes::{Buf as _, BytesMut};
use tokio::{sync::watch, time::Instant};

use super::*;

const MOST_UNCONFIRMED: u64 = 64 * 1024;
const MOST_AT_ONCE: usize = 64 * 1024;

/// One line of typing for each view. Every connection to the session carries it on from where the
/// session has it, so a lost connection loses no words and repeats none.
pub(crate) struct TypingLine {
    /// The session's computer knows the line by this.
    pub(super) id: Uuid,
    line: watch::Sender<Line>,
}

#[derive(Default)]
pub(super) struct Line {
    /// The session has everything before this.
    confirmed: u64,
    /// Where the next words start.
    end: u64,
    /// What the session did not confirm yet, and when it was typed.
    kept: VecDeque<(Bytes, Instant)>,
    /// Who waits until the session has everything before this.
    waiting: VecDeque<(u64, oneshot::Sender<()>)>,
    /// Whether a connection carried it already.
    carried: bool,
}

/// What became of the words that nobody had confirmed when the connection before was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carried {
    /// The session has them, or gets them now.
    On,
    /// It was too long ago, so what the session does not have does not go in any more.
    Late,
    /// The session does not know the line any more, so nobody can say what it has.
    Unknown,
}

impl Default for TypingLine {
    fn default() -> Self {
        Self {
            id: Uuid::now_v7(),
            line: watch::Sender::default(),
        }
    }
}

impl TypingLine {
    pub(crate) fn has_room(&self) -> bool {
        self.line.borrow().has_room()
    }

    /// Waits until there is room for more words.
    pub(crate) async fn room(&self) {
        drop(self.line.subscribe().wait_for(Line::has_room).await);
    }

    pub(crate) fn is_unconfirmed(&self) -> bool {
        let line = self.line.borrow();
        line.confirmed != line.end
    }

    pub(crate) fn write(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.line.send_modify(|line| {
                line.end += bytes.len() as u64;
                line.kept.push_back((bytes.into(), Instant::now()));
            });
        }
    }

    /// Says when the session has everything that was typed until now. It hears nothing when nobody
    /// can say so any more.
    pub(crate) fn delivered(&self) -> oneshot::Receiver<()> {
        let (told, delivered) = oneshot::channel();
        self.line.send_modify(|line| {
            line.waiting.push_back((line.end, told));
            line.tell();
        });
        delivered
    }

    pub(super) fn follow(&self) -> watch::Receiver<Line> {
        self.line.subscribe()
    }

    /// The words from `from` on that go in the next message.
    pub(super) fn after(&self, from: u64) -> Option<Bytes> {
        self.line.borrow().after(from)
    }

    pub(super) fn confirm(&self, offset: u64) -> Result<()> {
        let mut known = true;
        self.line.send_modify(|line| {
            known = (line.confirmed..=line.end).contains(&offset);
            if known {
                line.confirm(offset);
            }
        });
        known.ok_or_else(|| invalid("The host confirmed input that was not sent."))
    }

    /// The session ended, and it took everything before that.
    pub(super) fn confirm_all(&self) {
        self.line.send_modify(|line| line.confirm(line.end));
    }

    /// Where the first connection starts. A later one has to ask the session.
    pub(super) fn starts(&self) -> Option<u64> {
        let mut first = false;
        self.line
            .send_modify(|line| first = !std::mem::replace(&mut line.carried, true));
        first.then_some(0)
    }

    /// A new connection carries the line on. The session has everything before `has`.
    pub(super) fn go_on(&self, has: u64) -> Carried {
        let mut carried = Carried::On;
        self.line.send_modify(|line| {
            if !(line.confirmed..=line.end).contains(&has) {
                if line.confirmed != line.end {
                    carried = Carried::Unknown;
                }
                *line = Line::from(has);
                return;
            }
            line.confirm(has);
            let first = line.kept.front();
            if first.is_some_and(|(_, typed)| typed.elapsed() >= RECONNECT_WAIT) {
                carried = Carried::Late;
                *line = Line::from(has);
            }
        });
        carried
    }
}

#[cfg(test)]
impl TypingLine {
    /// What the session did not confirm yet.
    pub(crate) fn waits(&self) -> Vec<u8> {
        let line = self.line.borrow();
        let words = line.kept.iter().flat_map(|(bytes, _)| bytes.to_vec());
        words.collect()
    }

    pub(crate) fn arrives(&self) {
        self.confirm_all();
    }
}

impl Line {
    fn from(offset: u64) -> Self {
        Self {
            confirmed: offset,
            end: offset,
            carried: true,
            ..Self::default()
        }
    }

    const fn has_room(&self) -> bool {
        self.end - self.confirmed < MOST_UNCONFIRMED
    }

    /// What was typed at once stays together, so that nobody else types in the middle of a paste.
    fn after(&self, from: u64) -> Option<Bytes> {
        let mut skip = usize::try_from(from.checked_sub(self.confirmed)?).ok()?;
        let mut words = BytesMut::new();
        for (bytes, _) in &self.kept {
            let gone = skip.min(bytes.len());
            skip -= gone;
            let bytes = &bytes[gone..];
            if !words.is_empty() && words.len() + bytes.len() > MOST_AT_ONCE {
                break;
            }
            words.extend_from_slice(bytes);
        }
        (!words.is_empty()).then(|| words.freeze())
    }

    fn confirm(&mut self, offset: u64) {
        let mut gone = usize::try_from(offset - self.confirmed).unwrap_or(usize::MAX);
        self.confirmed = offset;
        while let Some((bytes, _)) = self.kept.front_mut() {
            let part = gone.min(bytes.len());
            bytes.advance(part);
            gone -= part;
            if !bytes.is_empty() {
                break;
            }
            self.kept.pop_front();
        }
        self.tell();
    }

    fn tell(&mut self) {
        while let Some((_, told)) = self.waiting.pop_front_if(|(end, _)| *end <= self.confirmed) {
            let _told = told.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_new_connection_carries_on_from_where_the_session_has_the_line() {
        let line = TypingLine::default();
        line.write(b"echo ".to_vec());
        line.write(b"one\r".to_vec());
        assert_eq!(line.go_on(7), Carried::On, "the session has \"echo on\"");
        assert_eq!(line.after(7).unwrap(), &b"e\r"[..]);
        let mut delivered = line.delivered();
        assert!(delivered.try_recv().is_err());
        line.confirm(9).unwrap();
        delivered.await.unwrap();
        assert!(line.after(9).is_none() && !line.is_unconfirmed());

        line.write(b"two\r".to_vec());
        tokio::time::advance(RECONNECT_WAIT).await;
        assert_eq!(line.go_on(10), Carried::Late, "old words never go in");
        assert!(line.after(10).is_none());

        line.write(b"three\r".to_vec());
        let lost = line.delivered();
        assert_eq!(line.go_on(0), Carried::Unknown);
        assert!(lost.await.is_err() && line.after(0).is_none());
        line.write(b"four\r".to_vec());
        assert_eq!(line.after(0).unwrap(), &b"four\r"[..]);
    }
}
