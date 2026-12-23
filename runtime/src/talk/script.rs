//! The sentences of an answer, and which of them the person heard.

use std::collections::VecDeque;

use crate::speech::Emotion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    pub(crate) heard: String,
    pub(crate) cut_off: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Script {
    lines: Vec<Line>,
}

#[derive(Debug, Clone)]
pub(super) struct Line {
    id: u64,
    pub(super) written: String,
    pub(super) said: String,
    emotion: Option<Emotion>,
    played: bool,
}

impl Script {
    pub(super) fn add(&mut self, id: u64, written: &str, said: &str, emotion: Option<Emotion>) {
        self.lines.push(Line {
            id,
            written: written.trim().to_owned(),
            said: said.trim().to_owned(),
            emotion,
            played: false,
        });
    }

    /// Its sentences again, under new names. What the voice still says of the old ones does not count.
    pub(super) fn reschedule(
        &mut self,
        last: &mut u64,
        include_played: bool,
    ) -> VecDeque<(u64, String, Option<Emotion>)> {
        self.lines
            .iter_mut()
            .filter(|line| include_played || !line.played)
            .map(|line| {
                line.played = false;
                *last += 1;
                line.id = *last;
                (line.id, line.said.clone(), line.emotion)
            })
            .collect()
    }

    pub(super) fn played(&mut self, id: u64) -> Option<&Line> {
        let line = self
            .lines
            .iter_mut()
            .find(|line| line.id == id && !line.played)?;
        line.played = true;
        Some(line)
    }

    pub(super) fn remove(&mut self, id: u64) -> bool {
        let before = self.lines.len();
        self.lines.retain(|line| line.id != id || line.played);
        self.lines.len() < before
    }

    pub(super) fn pending(&self, id: u64) -> Option<&Line> {
        self.lines.iter().find(|line| line.id == id && !line.played)
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub(super) fn heard(&self) -> Heard {
        let played = self.lines.iter().take_while(|line| line.played).count();
        Heard {
            heard: self.lines[..played]
                .iter()
                .map(|line| line.written.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            cut_off: self.lines.get(played).map(|line| line.written.clone()),
        }
    }
}
