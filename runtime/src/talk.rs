//! A talk with Dosi: the person speaks to a phone, and Dosi's voice answers. Inputs change it, and
//! `next` says what the runtime does for it.

mod aloud;
mod answers;
mod clock;
mod cloud;
mod cue;
mod ears;
mod fillers;
mod floor;
mod judge;
mod mel;
mod pause;
mod reach;
mod script;
mod spoken;
mod voice;

use std::{collections::VecDeque, fmt::Display, path::Path};

use tokio::{
    sync::mpsc,
    time::{Duration, Instant},
};

pub(crate) use ears::Microphone;
pub(crate) use script::Heard;
pub use voice::{RATE, Sound, Speaker};

use crate::{
    dosi::DosiItem,
    protocol::{Talk as Shown, TalkPhase},
    text::Text,
};
use answers::Answers;
use clock::Clock;
use cue::Cue;
use fillers::{FAREWELL, NOT_SENT};
use floor::{Action, Floor};
use pause::{Pause, Step};
use reach::Reach;
use voice::Voice;

const IDLE: Duration = Duration::from_mins(10);
const CLOSING: Duration = Duration::from_secs(3);

/// What the recognizer of the app understood, and where that is in the sound.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Words<'a> {
    pub done: &'a str,
    pub pending: &'a str,
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum News {
    Waits,
    Done,
    Failed,
}

/// What the ears, the voice and the speech service tell.
#[derive(Debug)]
pub(crate) enum Message {
    Heard(ears::Heard),
    Soniox {
        text: String,
        language: String,
        settled: bool,
        from: u32,
        to: u32,
    },
    /// The voice could not say this sentence.
    Unsaid(u64),
    /// The talk cannot go on.
    Failed(Text),
}

impl Message {
    fn broken(why: impl Display) -> Self {
        tracing::warn!(%why, "a talk with Dosi ended by itself");
        Self::Failed(text!("This device cannot talk with Dosi."))
    }
}

/// What the runtime does for a talk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Do {
    Send {
        text: String,
        heard: Option<Heard>,
        continues: bool,
        told: Vec<String>,
    },
    Answer {
        item: String,
        option: String,
    },
    Cut {
        turn: String,
    },
    /// The recognizer of the app gives its final words.
    Finish {
        last: bool,
    },
    Reach,
    Show,
    End(Option<Text>),
}

pub(crate) struct Talk {
    floor: Floor,
    pause: Pause,
    microphone: Microphone,
    voice: Voice,
    answers: Answers,
    does: VecDeque<Do>,
    /// What the app knows of `shown`.
    told: Shown,
    active: Instant,
    closing: Option<Instant>,
    reach: Reach,
    clock: Clock,
    cloud: Option<cloud::Listening>,
}

impl Talk {
    pub(crate) fn start(
        models: &Path,
        speaker: Speaker,
        messages: &mpsc::UnboundedSender<Message>,
    ) -> Self {
        let voice = Voice::start(models, speaker, messages.clone());
        let microphone = Microphone::open(models, None, messages.clone());
        Self::new(voice, microphone, None)
    }

    pub(crate) fn soniox(
        models: &Path,
        speaker: Speaker,
        messages: &mpsc::UnboundedSender<Message>,
        client: crate::speech::Client,
        languages: Vec<String>,
    ) -> Self {
        let (mic, listening) = cloud::Listening::start(client.clone(), languages, messages);
        let voice = Voice::soniox(speaker, client, listening.input.clone(), messages.clone());
        let microphone = Microphone::open(models, Some(mic), messages.clone());
        Self::new(voice, microphone, Some(listening))
    }

    fn new(voice: Voice, microphone: Microphone, cloud: Option<cloud::Listening>) -> Self {
        Self {
            floor: Floor::new(cloud.is_some()),
            pause: Pause::default(),
            microphone,
            voice,
            answers: Answers::default(),
            does: VecDeque::new(),
            told: Shown::default(),
            active: Instant::now(),
            closing: None,
            reach: Reach::default(),
            clock: Clock::default(),
            cloud,
        }
    }

    pub(crate) const fn uses_soniox(&self) -> bool {
        self.cloud.is_some()
    }

    pub(crate) fn spoken_language(&self) -> Option<&str> {
        self.cloud.as_ref().map(|cloud| cloud.language.as_str())
    }

    pub(crate) fn microphone(&self) -> Microphone {
        self.microphone.clone()
    }

    pub(crate) const fn shown(&self) -> &Shown {
        self.floor.shown()
    }

    /// What the runtime does next.
    pub(crate) fn next(&mut self) -> Option<Do> {
        self.does.pop_front()
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        if self.closing.is_some() {
            return self.closing;
        }
        [
            self.floor.due(),
            self.pause.due(),
            self.reach.due(),
            self.idle_at(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    fn idle_at(&self) -> Option<Instant> {
        if self.shown().phase == TalkPhase::Listening {
            Some(self.active + IDLE)
        } else {
            self.reach.lost_since().map(|since| since + IDLE)
        }
    }

    pub(crate) fn end(&mut self, now: Instant) {
        self.close(false, now);
    }

    fn close(&mut self, farewell: bool, now: Instant) {
        if self.closing.is_some() {
            return;
        }
        self.voice.hush();
        if let Some(listening) = &mut self.cloud {
            listening.stop();
        }
        if farewell {
            self.voice.say(voice::LINE, FAREWELL.to_owned(), None, None);
        }
        self.voice.cue(Cue::Ended);
        self.closing = Some(now + CLOSING);
    }

    /// Words from the app. The last ones for the sound so far are `settled`.
    pub(crate) fn words(&mut self, words: Words<'_>, settled: bool, now: Instant) {
        if self.closing.is_some() || self.cloud.is_some() {
            return;
        }
        let heard = !words.done.trim().is_empty() || !words.pending.trim().is_empty();
        // Without a place in the sound they only say that no more words come.
        if heard || !settled || words.from != 0.0 || words.to != 0.0 {
            if !self.floor.takes(words.from, words.to) {
                return;
            }
            self.floor.words(words.done, words.pending, now);
        }
        let mut step = None;
        if heard {
            self.active = now;
            step = self.pause.words(self.floor.ending(), now);
        }
        if settled {
            step = self.pause.final_words();
        }
        self.step(step, now);
        self.act(now);
    }

    pub(crate) fn sounded(&mut self, sentence: u64, ended: bool, now: Instant) {
        let incomplete = ended && !self.voice.played(sentence);
        if self.closing.is_some() {
            if sentence == voice::END_CUE && ended {
                self.does.push_back(Do::End(None));
            }
            return;
        }
        if matches!(sentence, voice::CUE | voice::END_CUE) {
            return;
        }
        if incomplete {
            self.floor.failed(sentence, now);
        } else if ended {
            self.floor.played(sentence, now);
        } else if self.floor.sound_started(sentence)
            && let Some(times) = self.clock.sounded(now)
        {
            tracing::info!(
                heard_ms = times.heard.as_millis(),
                answer_ms = times.answer.as_millis(),
                voice_ms = times.voice.as_millis(),
                "the first sound of an answer in a talk with Dosi"
            );
        }
        self.act(now);
    }

    pub(crate) fn message(&mut self, message: Message, now: Instant) {
        if self.closing.is_some() {
            return;
        }
        match message {
            Message::Failed(problem) => self.does.push_back(Do::End(Some(problem))),
            Message::Unsaid(sentence) => self.floor.failed(sentence, now),
            Message::Soniox {
                text,
                language,
                settled,
                from,
                to,
            } => {
                let place = |at: u32| f64::from(at) / 1000.;
                if settled && !self.floor.takes(place(from), place(to)) {
                    self.floor.words("", "", now);
                } else {
                    if text.chars().any(char::is_alphanumeric) {
                        self.active = now;
                    }
                    self.floor.words("", &text, now);
                    if settled {
                        self.step(Some(Step::End), now);
                        self.speaks(language);
                    }
                }
            }
            Message::Heard(ears::Heard::Ready) => {
                self.voice.cue(Cue::Ready);
                self.does.push_back(Do::Show);
            }
            Message::Heard(ears::Heard::Voice(speaks)) => {
                if !speaks {
                    self.clock.quiet(ears::STOPS_AFTER, now);
                }
                self.floor.voice(speaks, now);
                if self.cloud.is_none() {
                    let step = self.pause.voice(speaks, now);
                    self.step(step, now);
                }
            }
            Message::Heard(ears::Heard::Finished(finished)) => {
                let step = self.pause.judged(finished, self.floor.ending(), now);
                self.step(step, now);
            }
        }
        self.act(now);
    }

    /// Dosi answers in the language of the message that goes to it now.
    fn speaks(&mut self, language: String) {
        let known = language.len() == 2 && language.bytes().all(|c| c.is_ascii_lowercase());
        let says = |text| judge::judge(text, "") != judge::Verdict::Acknowledgement;
        if let Some(cloud) = &mut self.cloud
            && known
            && self.floor.sends().is_some_and(says)
        {
            cloud.language = language;
        }
    }

    pub(crate) fn session_news(&mut self, session: &str, news: News, now: Instant) {
        if self.closing.is_none() {
            self.floor.news(&fillers::session(session, news), now);
        }
    }

    /// What Dosi wrote. A turn is over when it is not `unfinished` any more.
    pub(crate) fn hears(
        &mut self,
        items: &[DosiItem],
        unfinished: impl Fn(&str) -> bool,
        now: Instant,
    ) {
        if self.closing.is_some() {
            return;
        }
        for item in items {
            self.answers.item(item, &mut self.floor, now);
        }
        self.answers.settle(unfinished, &mut self.floor, now);
        self.act(now);
    }

    /// What became of `Do::Send`: the turn that answers, if it went.
    pub(crate) fn sent(&mut self, turn: Option<&str>, now: Instant) {
        if let Some(turn) = turn {
            self.floor.sent(turn);
            self.answers.expect(turn);
        }
        self.answered(turn.is_some(), now);
    }

    /// Whether `Do::Answer` went.
    pub(crate) fn answered(&mut self, sent: bool, now: Instant) {
        if sent {
            self.floor.accepted();
        } else {
            self.floor.unsent(NOT_SENT, now);
        }
        self.act(now);
    }

    /// Does what time brings. `taken` says whether the computer has a turn.
    pub(crate) fn tick(&mut self, taken: impl Fn(&str) -> bool, now: Instant) {
        if let Some(at) = self.closing {
            if now >= at {
                self.does.push_back(Do::End(None));
            }
            return;
        }
        let reached = self.floor.awaits().is_none_or(taken);
        let tries = self.reach.follow(reached, now);
        if self.idle_at().is_some_and(|at| now >= at) {
            return self.close(false, now);
        }
        if tries {
            self.does.push_back(Do::Reach);
        }
        self.floor.tick(reached, now);
        let step = self.pause.tick(now);
        self.step(step, now);
        self.act(now);
    }

    fn step(&mut self, step: Option<Step>, now: Instant) {
        match step {
            Some(Step::Finish { last }) => self.does.push_back(Do::Finish { last }),
            Some(Step::End) => {
                self.microphone.new_words();
                self.floor.utterance_end(now);
            }
            None => {}
        }
    }

    /// Does what the floor decided, or leaves it to the runtime.
    fn act(&mut self, now: Instant) {
        for action in self.floor.take(self.reach.lost_since().is_none()) {
            match action {
                Action::Send {
                    text,
                    heard,
                    continues,
                    told,
                } => {
                    self.clock.sent(now);
                    self.pause.sent(continues, now);
                    self.does.push_back(match self.answers.chosen(&text) {
                        Some((item, option)) => Do::Answer { item, option },
                        None => Do::Send {
                            text,
                            heard,
                            continues,
                            told,
                        },
                    });
                }
                Action::Cut { turn } => self.does.push_back(Do::Cut { turn }),
                Action::Say {
                    sentence,
                    text,
                    emotion,
                } => {
                    self.clock.said(now);
                    let language = self.spoken_language().map(str::to_owned);
                    self.voice.say(sentence, text, language, emotion);
                }
                Action::Fill { text } => {
                    let words = aloud::say(&[aloud::Piece {
                        text: &text,
                        code: false,
                    }]);
                    self.voice.say(voice::LINE, words, None, None);
                    self.active = now;
                }
                Action::Hush => self.voice.hush(),
                Action::Silent => self.voice.end_segment(),
                Action::Cue(cue) => self.voice.cue(cue),
                Action::Pulse(sentence) => self.voice.pulse(sentence),
                Action::StopPulse(sentence) => self.voice.stop_pulse(sentence),
                Action::Bye => self.close(true, now),
            }
        }
        if *self.floor.shown() != self.told {
            self.told.clone_from(self.floor.shown());
            self.active = now;
            self.does.push_back(Do::Show);
        }
    }
}

pub(crate) fn told_note(told: &[String]) -> String {
    let lines: Vec<String> = told.iter().map(|line| format!("\"{line}\"")).collect();
    format!(
        "(Kodosi's voice told the person since their last message: {})",
        lines.join(" ")
    )
}

pub(crate) const CONTINUES: &str = "(The person went on speaking before you answered. Their last \
    message and this one are one message: answer them together.)";

pub(crate) fn heard_note(heard: &Heard) -> String {
    match (heard.heard.is_empty(), &heard.cut_off) {
        (true, Some(cut_off)) => format!(
            "(The person stopped your last answer while the voice said: \"{cut_off}\" They heard \
             nothing after it.)"
        ),
        (false, Some(cut_off)) => format!(
            "(The person stopped your last answer. They heard: \"{}\" The voice was at: \
             \"{cut_off}\" They heard nothing after it.)",
            heard.heard
        ),
        (false, None) => format!(
            "(The person spoke over the end of your last answer. They heard: \"{}\")",
            heard.heard
        ),
        (true, None) => "(The person stopped your last answer before they heard it.)".to_owned(),
    }
}

#[cfg(test)]
mod tests;
