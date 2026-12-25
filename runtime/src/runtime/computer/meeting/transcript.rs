//! What people say in a meeting, line by line in the order in which they said it.

use std::collections::VecDeque;

use crate::speech::{ListenSide, ListenWord};

const PAUSE: u32 = 1_500;
const LONG_LINE: usize = 600;
const LONGEST_LINE: usize = 1_200;
const STALLED: u32 = 20_000;
const ECHO_NEAR: u32 = 700;
const ECHO_PIECE: usize = 3;
const ECHO_RECENT: u32 = 60_000;
const SPEECH_GAP: u32 = 150;
const SAID: usize = 2_000;

/// How much of a line is the others' voice, heard again.
enum Echo {
    None,
    Whole,
    /// These words are the person's own.
    Part(Vec<ListenWord>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Voice {
    You,
    Other(Option<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    pub(crate) start: u32,
    pub(crate) voice: Voice,
    pub(crate) text: String,
}

struct Spoken {
    voice: Voice,
    words: Vec<ListenWord>,
    length: usize,
}

impl Spoken {
    fn start(&self) -> u32 {
        self.words.first().map_or(0, |word| word.start)
    }

    fn end(&self) -> u32 {
        self.words.last().map_or(0, |word| word.end)
    }

    fn line(&self) -> Line {
        Line {
            start: self.start(),
            voice: self.voice,
            text: self
                .words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<String>()
                .trim()
                .to_owned(),
        }
    }
}

#[derive(Default)]
struct Side {
    open: Option<Spoken>,
    done: VecDeque<Spoken>,
    last: Option<Voice>,
    until: u32,
}

impl Side {
    fn close(&mut self) {
        if let Some(open) = self.open.take() {
            self.done.push_back(open);
        }
    }

    fn cut(&mut self, start: u32) {
        let Some(open) = &mut self.open else {
            return;
        };
        let earlier = open.words.partition_point(|word| word.start < start);
        if earlier == 0 {
            return;
        }
        let rest = open.words.split_off(earlier);
        let length = rest.iter().map(|word| word.text.len()).sum();
        let later = Spoken {
            voice: open.voice,
            words: rest,
            length,
        };
        let cut = std::mem::replace(open, later);
        if open.words.is_empty() {
            self.open = None;
        }
        self.done.push_back(cut);
    }
}

#[derive(Default)]
pub(crate) struct Transcript {
    you: Side,
    others: Side,
    speakers: Vec<u8>,
    /// The latest words of the others, each with its start and end.
    said: VecDeque<(u32, u32, String)>,
    /// When the microphone last heard one of them again.
    echoed: Option<u32>,
}

impl Transcript {
    /// In a room one microphone hears everybody.
    pub(super) fn of_a_room() -> Self {
        let mut transcript = Self::default();
        transcript.you.until = u32::MAX;
        transcript
    }

    pub(crate) fn hear(
        &mut self,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    ) -> Vec<Line> {
        for word in words {
            if word.text.trim().is_empty() {
                continue;
            }
            let voice = match side {
                ListenSide::You => Voice::You,
                ListenSide::Others => match word.speaker {
                    Some(speaker) => Voice::Other(Some(self.number(speaker))),
                    None => self.others.last.unwrap_or(Voice::Other(None)),
                },
            };
            if side == ListenSide::Others {
                for said in plain_words(&word.text) {
                    self.said.push_back((word.start, word.end, said));
                }
                while self.said.len() > SAID {
                    self.said.pop_front();
                }
            }
            let heard = self.side(side);
            if heard.open.as_ref().is_some_and(|open| {
                open.voice != voice || word.start.saturating_sub(open.end()) >= PAUSE
            }) {
                heard.close();
            }
            heard.last = Some(voice);
            let ends_sentence = word
                .text
                .trim_end()
                .ends_with(['.', '?', '!', '。', '？', '！']);
            let open = heard.open.get_or_insert_with(|| Spoken {
                voice,
                words: Vec::new(),
                length: 0,
            });
            open.length += word.text.len();
            open.words.push(word);
            if open.length >= LONGEST_LINE || (open.length >= LONG_LINE && ends_sentence) {
                heard.close();
            }
        }
        let heard = self.side(side);
        heard.until = heard.until.max(until);
        if let Some(open) = &heard.open {
            heard.until = heard.until.max(open.end());
            if heard.until.saturating_sub(open.end()) >= PAUSE {
                heard.close();
            }
        }
        self.release(false)
    }

    pub(crate) fn finish(&mut self) -> Vec<Line> {
        self.you.close();
        self.others.close();
        self.release(true)
    }

    fn side(&mut self, side: ListenSide) -> &mut Side {
        match side {
            ListenSide::You => &mut self.you,
            ListenSide::Others => &mut self.others,
        }
    }

    fn number(&mut self, speaker: u8) -> u8 {
        let place = self
            .speakers
            .iter()
            .position(|known| *known == speaker)
            .unwrap_or_else(|| {
                self.speakers.push(speaker);
                self.speakers.len() - 1
            });
        u8::try_from(place + 1).unwrap_or(u8::MAX)
    }

    /// Gives the lines that nothing earlier can come before any more.
    fn release(&mut self, all: bool) -> Vec<Line> {
        let mut lines = Vec::new();
        loop {
            let you = self.you.done.front().map(Spoken::start);
            let others = self.others.done.front().map(Spoken::start);
            let side = match (you, others) {
                (None, None) => break,
                (Some(you), Some(others)) if you < others => ListenSide::You,
                (Some(_), None) => ListenSide::You,
                _ => ListenSide::Others,
            };
            let (own, other) = match side {
                ListenSide::You => (&mut self.you, &mut self.others),
                ListenSide::Others => (&mut self.others, &mut self.you),
            };
            let Some(next) = own.done.front() else {
                break;
            };
            let (start, end) = (next.start(), next.end());
            let stalled = own.until >= end.saturating_add(STALLED);
            if !all && other.until < end && !stalled {
                break;
            }
            if side == ListenSide::You {
                match self.echo() {
                    Echo::None => {}
                    Echo::Whole => {
                        self.you.done.pop_front();
                        continue;
                    }
                    Echo::Part(kept) => {
                        if let Some(line) = self.you.done.front_mut() {
                            line.length = kept.iter().map(|word| word.text.len()).sum();
                            line.words = kept;
                        }
                        continue;
                    }
                }
            }
            let other = match side {
                ListenSide::You => &mut self.others,
                ListenSide::Others => &mut self.you,
            };
            if other.open.as_ref().is_some_and(|open| open.start() < start) {
                other.cut(start);
                continue;
            }
            if let Some(spoken) = self.side(side).done.pop_front() {
                lines.push(spoken.line());
            }
        }
        lines
    }

    /// Looks for the others in the next words of the person. The microphone hears them too when they
    /// come out of a speaker.
    fn echo(&mut self) -> Echo {
        let Some(line) = self.you.done.front() else {
            return Echo::None;
        };
        let words = &line.words;
        let said = words
            .iter()
            .map(|word| self.was_said(word))
            .collect::<Vec<_>>();
        // One word alone can be the same by chance.
        let echo = (0..words.len())
            .map(|at| said[at] && (at > 0 && said[at - 1] || said.get(at + 1) == Some(&true)))
            .collect::<Vec<_>>();
        let (mut kept, mut echoed, mut end) = (Vec::new(), self.echoed, 0);
        for run in echo.chunk_by(|a, b| a == b) {
            let piece = &words[end..end + run.len()];
            end += run.len();
            let last = &piece[piece.len() - 1];
            if run[0] {
                echoed = Some(last.start);
                continue;
            }
            // A few words beside an echo are one too, only misheard, if the others spoke meanwhile.
            let beside = end < words.len()
                || echoed.is_some_and(|at| last.end.saturating_sub(at) <= ECHO_RECENT);
            if !(beside && piece.len() <= ECHO_PIECE && self.covered(piece) >= 5) {
                kept.extend_from_slice(piece);
            }
        }
        let echoes = echo.iter().filter(|echo| **echo).count();
        let whole = kept.is_empty() || echoes * 10 >= words.len() * 4 && self.covered(&kept) >= 8;
        let none = kept.len() == words.len();
        self.echoed = echoed;
        if whole {
            Echo::Whole
        } else if none {
            Echo::None
        } else {
            Echo::Part(kept)
        }
    }

    /// Whether the others said this word at that time.
    fn was_said(&self, word: &ListenWord) -> bool {
        let mut words = plain_words(&word.text).peekable();
        words.peek().is_some()
            && words.all(|plain| {
                self.said.iter().any(|(start, _, said)| {
                    *said == plain && start.abs_diff(word.start) <= ECHO_NEAR
                })
            })
    }

    /// How many tenths of the time of these words the others spoke.
    fn covered(&self, words: &[ListenWord]) -> u32 {
        let (Some(first), Some(last)) = (words.first(), words.last()) else {
            return 0;
        };
        let start = first.start;
        let end = last.end.max(start.saturating_add(1));
        if end <= start {
            return 0;
        }
        let mut spans: Vec<(u32, u32)> = self
            .said
            .iter()
            .map(|(said_start, said_end, _)| {
                (
                    said_start.saturating_sub(SPEECH_GAP).max(start),
                    said_end.saturating_add(SPEECH_GAP).min(end),
                )
            })
            .filter(|(from, to)| from < to)
            .collect();
        spans.sort_unstable();
        let (mut covered, mut reached) = (0u64, start);
        for (from, to) in spans {
            let from = from.max(reached);
            if to > from {
                covered += u64::from(to - from);
                reached = to;
            }
        }
        u32::try_from(covered * 10 / u64::from(end - start)).unwrap_or(10)
    }
}

fn plain_words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}
