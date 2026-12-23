//! Whose turn it is in a talk: the person's or Dosi's. Inputs change it, `tick` does what time
//! brings, and `take` says what to do.

mod answer;
mod person;
mod wait;

use std::collections::VecDeque;

use tokio::time::{Duration, Instant};

use super::{
    cue::Cue,
    fillers::{Fillers, IN_THE_CHAT, UNREACHED},
    judge::{self, Command, Ending, Verdict},
    script::{Heard, Script},
    spoken::{Line, Spoken},
    voice::LINE,
};
use crate::{
    protocol::{Talk as Shown, TalkPhase},
    speech::Emotion,
};

const FILL_AFTER: Duration = Duration::from_millis(1_600);
const FILL_GAP: Duration = Duration::from_millis(1_500);
const STEP_SETTLES: Duration = Duration::from_millis(300);
const STILL_AGAIN: Duration = Duration::from_secs(30);
const UNREACHED_AFTER: Duration = Duration::from_secs(4);
const FILL_ECHO: Duration = Duration::from_secs(3);
const SETTLE_AFTER: Duration = Duration::from_millis(250);
const WHOLE_AFTER: Duration = Duration::from_millis(400);
const QUIET_AFTER: Duration = Duration::from_millis(600);
const ECHO_AFTER: Duration = Duration::from_secs(1);
const LOW_AFTER_NOISE: Duration = Duration::from_millis(700);
const WORDS_AFTER_VOICE: Duration = Duration::from_millis(900);
const WORDS_AFTER_A_VOICE: Duration = Duration::from_millis(1_500);
const SOUND_AFTER: Duration = Duration::from_millis(500);
const NEWS_AFTER: Duration = Duration::from_millis(500);
const NEWS_GAP: Duration = Duration::from_millis(2_500);
const NEWS_LIFE: Duration = Duration::from_mins(2);
const MOST_NEWS: usize = 3;
const AHEAD: usize = 2;
const CUT_MEMORY: usize = 8;
const OVERLAP: f64 = 0.05;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Action {
    Send {
        text: String,
        heard: Option<Heard>,
        continues: bool,
        told: Vec<String>,
    },
    Cut {
        turn: String,
    },
    Say {
        sentence: u64,
        text: String,
        emotion: Option<Emotion>,
    },
    /// A line of the talk itself, in Dosi's voice.
    Fill {
        text: String,
    },
    Hush,
    /// Dosi's voice is over for now.
    Silent,
    Cue(Cue),
    Pulse(u64),
    StopPulse(u64),
    Bye,
}

/// What the microphone hears until the person is done, which can include Dosi's own voice.
#[derive(Debug, Default)]
struct Utterance {
    done: String,
    pending: String,
    /// It stopped Dosi's voice.
    interrupted: bool,
    /// A voice came with it that is not Dosi's.
    voiced: bool,
    /// What Dosi's voice says meanwhile, and what it said right before.
    said: String,
    said_before: String,
    /// The words that came while only Dosi's voice sounded.
    dosis_words: Vec<String>,
    /// What `said` and `said_before` have already.
    over: Vec<u64>,
    last: Option<Instant>,
    line: Option<Instant>,
    /// Where it ends in the sound of the microphone.
    through: f64,
}

impl Utterance {
    /// The words of the person alone.
    fn own(&self) -> String {
        let text = self.text();
        let own = judge::own(&text, &self.dosis());
        if own.is_empty() && self.voiced {
            return judge::own(&text, &self.said).to_owned();
        }
        let stayed = judge::words(&text)
            .iter()
            .zip(&self.dosis_words)
            .take_while(|(now, before)| now == before)
            .count();
        let later = judge::after_words(&text, stayed);
        let own = if later.len() < own.len() { later } else { own };
        own.to_owned()
    }

    fn dosis(&self) -> String {
        format!("{}{}", self.said, self.said_before)
    }

    fn is_dosis_voice(&self) -> bool {
        !self.voiced && (!self.said.is_empty() || !self.said_before.is_empty())
    }

    fn text(&self) -> String {
        let parts = [self.done.trim(), self.pending.trim()];
        parts.join(" ").trim().to_owned()
    }

    /// Dosi's voice says this. It counts as said before if an answer does not sound now.
    fn hears(&mut self, words: &str, speaks: bool) {
        let said = if speaks {
            &mut self.said
        } else {
            &mut self.said_before
        };
        said.push('\n');
        said.push_str(words);
    }
}

/// What Dosi does now, for the person who waits.
#[derive(Debug)]
struct Progress {
    id: String,
    line: String,
}

#[derive(Debug, Default)]
struct Answer {
    turn: Option<String>,
    message: Option<String>,
    spoken: Spoken,
    emotion: Option<Emotion>,
    script: Script,
    /// Sentences that the voice did not get yet, and how many of the others have not sounded.
    waiting: VecDeque<(u64, String, Option<Emotion>)>,
    given: usize,
    sounding: VecDeque<u64>,
    asks: bool,
    ended: bool,
    /// It repeats what the person heard already.
    again: bool,
    step: Option<Progress>,
    /// When words count as a sentence although more may follow.
    settle_at: Option<Instant>,
    /// When a step shows that the words before it were all.
    whole_at: Option<Instant>,
    /// When a silence between two sentences means that Dosi works on.
    quiet_at: Option<Instant>,
}

impl Answer {
    fn has_sound(&self) -> bool {
        !self.sounding.is_empty() || self.given > 0 || !self.waiting.is_empty()
    }

    fn is_of(&self, turn: &str) -> bool {
        self.turn.as_deref() == Some(turn)
    }

    fn due(&self) -> Option<Instant> {
        [self.settle_at, self.whole_at, self.quiet_at]
            .into_iter()
            .flatten()
            .min()
    }
}

/// The person waits, and nothing sounds. There is one as long as Dosi thinks.
#[derive(Debug)]
struct Wait {
    since: Instant,
    /// When the person hears a line or a sound again.
    next: Option<Instant>,
    check: Instant,
    step: Option<Progress>,
    announced: bool,
    unreachable: u32,
    /// Nothing of the answer to the last words was heard.
    unheard: bool,
}

impl Wait {
    fn new(unheard: bool, now: Instant) -> Self {
        Self {
            since: now,
            next: Some(now + FILL_AFTER),
            check: now + UNREACHED_AFTER,
            step: None,
            announced: false,
            unreachable: 0,
            unheard,
        }
    }
}

/// The line of the talk itself that the voice says now.
#[derive(Debug, Default)]
struct OwnLine {
    step: Option<String>,
    queued: bool,
    sounds: bool,
    news: Option<(String, Instant)>,
}

#[derive(Debug, Default)]
pub(super) struct Floor {
    multilingual: bool,
    /// What the app shows.
    shown: Shown,
    out: Vec<Action>,
    utterance: Utterance,
    /// What the person heard of the answer that they stopped, for their next message.
    heard: Option<Heard>,
    answer: Option<Answer>,
    /// The turns that the person stopped.
    cut: VecDeque<String>,
    last_sentence: u64,
    pulse: Option<u64>,
    wait: Option<Wait>,
    filled: Option<(String, Instant)>,
    said_last: Option<(String, Instant)>,
    full_at: Option<Instant>,
    /// Until when a voice may still turn into words.
    words_by: Option<Instant>,
    voice: bool,
    voice_ended: Option<Instant>,
    fillers: Fillers,
    awaited: VecDeque<String>,
    ended_through: f64,
    /// The last answer, to say it again.
    last: Option<Script>,
    news: VecDeque<(String, Instant)>,
    news_at: Option<Instant>,
    /// The news that the person heard since their last message.
    told: Vec<String>,
    line: OwnLine,
    /// Nothing sounds before, because the person may go on.
    quiet_until: Option<Instant>,
    /// Why the last message did not go, as soon as something may sound.
    unsent: Option<String>,
}

impl Floor {
    pub(super) fn new(multilingual: bool) -> Self {
        Self {
            multilingual,
            ..Self::default()
        }
    }

    pub(super) const fn shown(&self) -> &Shown {
        &self.shown
    }

    /// The turn that the person waits for longest.
    pub(super) fn awaits(&self) -> Option<&str> {
        self.awaited.front().map(String::as_str)
    }

    pub(super) fn due(&self) -> Option<Instant> {
        let wait = self.wait.as_ref();
        [
            self.answer.as_ref().and_then(Answer::due),
            self.full_at,
            self.words_by,
            self.news_at,
            self.quiet_until,
            wait.map(|wait| wait.next.unwrap_or(wait.check)),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// The message that goes to Dosi now.
    pub(super) fn sends(&self) -> Option<&str> {
        self.out.iter().find_map(|action| match action {
            Action::Send { text, .. } => Some(text.as_str()),
            _ => None,
        })
    }

    /// What to do now. `reached` says whether Dosi's computer is there.
    pub(super) fn take(&mut self, reached: bool) -> Vec<Action> {
        let mut actions = std::mem::take(&mut self.out);
        let waiting =
            reached && self.wait.as_ref().is_some_and(|wait| wait.next.is_none()) && !self.busy();
        if !waiting && let Some(id) = self.pulse.take() {
            actions.insert(0, Action::StopPulse(id));
        } else if waiting && self.pulse.is_none() {
            let sentence = self.next_sentence();
            self.pulse = Some(sentence);
            actions.push(Action::Pulse(sentence));
        }
        actions
    }

    fn next_sentence(&mut self) -> u64 {
        self.last_sentence += 1;
        self.last_sentence
    }

    fn unheard(&self) -> bool {
        self.wait.as_ref().is_some_and(|wait| wait.unheard)
    }

    fn hush(&mut self) {
        self.pulse = None;
        if self.line.queued && !self.line.sounds {
            self.filled = None;
        }
        self.line = OwnLine::default();
        self.shown.saying.clear();
        self.shown.low = false;
        self.out.push(Action::Hush);
    }

    pub(super) fn tick(&mut self, reached: bool, now: Instant) {
        let is_due = |at: &mut Instant| *at <= now;
        if let Some(answer) = &mut self.answer {
            let settled = answer.settle_at.take_if(is_due).is_some();
            let whole = answer.whole_at.take_if(is_due).is_some();
            let quiet = answer.quiet_at.take_if(is_due).is_some();
            if settled {
                let lines = answer.spoken.settle();
                self.queue(lines);
                self.give();
            }
            if whole {
                self.last_words();
            }
            if quiet {
                self.goes_quiet(now);
            }
        }
        if self.full_at.take_if(is_due).is_some() && self.utterance.text().is_empty() {
            self.full();
        }
        if self.words_by.take_if(is_due).is_some() {
            if self.multilingual && self.voice {
                self.words_by = Some(now + WORDS_AFTER_VOICE);
            } else {
                self.give();
            }
        }
        if self.news_at.is_some_and(|at| now >= at) {
            self.tell_news(now);
        }
        if self.quiet_until.is_some_and(|at| now >= at) {
            self.sound_after_words(now);
        }
        self.fill(reached, now);
    }

    /// Dosi speaks at full volume again.
    fn full(&mut self) {
        self.full_at = None;
        self.shown.low = false;
    }

    /// Dosi says nothing from now on.
    fn silent(&mut self, phase: TalkPhase) {
        self.shown.saying.clear();
        if std::mem::replace(&mut self.shown.phase, phase) == TalkPhase::Speaking {
            self.out.push(Action::Silent);
        }
    }

    fn listen(&mut self) {
        if let Some(answer) = &mut self.answer {
            answer.settle_at = None;
        }
        self.wait = None;
        self.full();
        self.silent(TalkPhase::Listening);
    }

    fn think(&mut self, unheard: bool, now: Instant) {
        self.wait = Some(Wait::new(unheard, now));
        self.silent(TalkPhase::Thinking);
    }

    fn forget(&mut self, turn: String) {
        self.cut.push_back(turn);
        self.cut.retain_back(CUT_MEMORY);
    }

    fn is_cut(&self, turn: &str) -> bool {
        self.cut.iter().any(|cut| cut == turn)
    }

    fn speaks(&self) -> bool {
        self.shown.phase == TalkPhase::Speaking
            && self.answer.as_ref().is_some_and(Answer::has_sound)
    }

    fn asks(&self) -> bool {
        self.answer.as_ref().is_some_and(|answer| answer.asks)
    }
}

#[cfg(test)]
mod tests;
