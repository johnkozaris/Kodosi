//! Whose turn it is in a talk: the person's or Dosi's. Inputs change it, `tick` does what time
//! brings, and `take` says what to do.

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

/// How long until the person hears the same again, after they heard it so many times.
fn still_again(times: u32) -> Duration {
    STILL_AGAIN * 2_u32.pow(times.saturating_sub(1).min(3))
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

    /// Whether words are new. Those of an earlier utterance can come once more.
    pub(super) fn takes(&mut self, from: f64, to: f64) -> bool {
        if from < self.ended_through - OVERLAP {
            return false;
        }
        self.utterance.through = self.utterance.through.max(to);
        true
    }

    fn words_after_voice(&self) -> Duration {
        if self.multilingual {
            crate::speech::ENDPOINT_DELAY + WORDS_AFTER_VOICE
        } else {
            WORDS_AFTER_A_VOICE
        }
    }

    pub(super) fn words(&mut self, done: &str, pending: &str, now: Instant) {
        if !done.trim().is_empty() {
            self.utterance.done.push(' ');
            self.utterance.done.push_str(done.trim());
        }
        pending.clone_into(&mut self.utterance.pending);
        if self.utterance.text().is_empty() {
            self.utterance = Utterance {
                through: self.utterance.through,
                ..Utterance::default()
            };
            return self.show_words(String::new(), false);
        }
        self.words_by = None;
        self.utterance.voiced |= self.voice
            || self
                .voice_ended
                .is_some_and(|at| now.duration_since(at) < self.words_after_voice());
        self.hears_dosi(now);
        let text = self.utterance.own();
        let resumed = !text.is_empty();
        self.show_words(text, false);
        if resumed {
            self.hold_unheard(now);
        }
        if self.speaks()
            && !self.utterance.interrupted
            && self.utterance.voiced
            && self.interrupting()
        {
            self.utterance.interrupted = true;
            self.interrupt();
        }
        if self.line.queued
            && self.utterance.voiced
            && self.answer.as_ref().is_none_or(|answer| answer.given == 0)
            && (!self.line.sounds || self.interrupting())
        {
            self.stop_line(now);
        }
    }

    /// Shows what the person says or, when it is `done`, the last message that went to Dosi.
    fn show_words(&mut self, text: String, done: bool) {
        let went = std::mem::replace(&mut self.shown.heard, done);
        if !done || !text.is_empty() {
            self.shown.words = text;
        } else if !went {
            self.shown.words.clear();
        }
    }

    fn interrupting(&self) -> bool {
        let text = self.utterance.text();
        match judge::judge(&text, &self.utterance.dosis()) {
            Verdict::Interrupt => true,
            Verdict::Unclear if self.multilingual => {
                let own = self.utterance.own();
                match judge::multilingual_command(&own) {
                    Some(Command::Stop | Command::Wait) => !self.asks(),
                    Some(_) => false,
                    // Don't split question choices into individual characters to detect a phrase.
                    None => {
                        let signs = own.chars().filter(|c| crate::speech::cjk(*c).is_some());
                        signs.count() > 1
                    }
                }
            }
            _ => false,
        }
    }

    /// Notes what the microphone may hear of Dosi's voice.
    fn hears_dosi(&mut self, now: Instant) {
        let utterance = &mut self.utterance;
        let speaks = self
            .answer
            .as_ref()
            .is_some_and(|answer| !answer.sounding.is_empty());
        if let Some(answer) = &self.answer {
            for id in &answer.sounding {
                if utterance.over.contains(id) {
                    continue;
                }
                utterance.over.push(*id);
                if let Some(line) = answer.script.pending(*id) {
                    utterance.hears(&line.said, true);
                    utterance.hears(&line.written, true);
                }
            }
        }
        let recent = |at: Instant, echo: Duration| now.duration_since(at) < echo;
        if let Some((sentence, at)) = &self.said_last
            && recent(*at, ECHO_AFTER)
            && utterance.last.replace(*at) != Some(*at)
        {
            utterance.hears(sentence, speaks);
        }
        if let Some((line, at)) = &self.filled
            && recent(*at, FILL_ECHO)
            && utterance.line.replace(*at) != Some(*at)
        {
            utterance.hears(line, speaks);
        }
    }

    pub(super) fn ending(&self) -> Ending {
        judge::ending(&self.utterance.own())
    }

    fn unheard(&self) -> bool {
        self.wait.as_ref().is_some_and(|wait| wait.unheard)
    }

    /// An answer that did not sound yet waits until the person is done. Says whether one does.
    fn hold_unheard(&mut self, now: Instant) -> bool {
        let unheard = self.unheard();
        let answer = self.answer.as_mut();
        let Some(answer) =
            answer.filter(|answer| unheard && answer.given > 0 && answer.sounding.is_empty())
        else {
            return false;
        };
        answer.waiting = answer.script.reschedule(&mut self.last_sentence, false);
        answer.given = 0;
        self.stop_line(now);
        true
    }

    pub(super) fn voice(&mut self, speaks: bool, now: Instant) {
        self.voice = speaks;
        if !speaks {
            self.voice_ended = Some(now);
            let endpoint = self.multilingual && self.quiet_until.is_some();
            if self.unheard()
                && (!endpoint || self.words_by.is_some())
                && self.utterance.own().is_empty()
            {
                self.words_by = Some(now + self.words_after_voice());
            }
            if endpoint {
                self.sound_after_words(now);
            } else if self.shown.low {
                self.full_at = Some(now + LOW_AFTER_NOISE);
            }
            return;
        }
        if self.utterance.is_dosis_voice() {
            self.utterance.dosis_words = judge::words(&self.utterance.text());
        }
        self.full_at = None;
        self.words_by = Some(now + WORDS_AFTER_VOICE);
        if self.hold_unheard(now) {
            return;
        }
        let given = self.answer.as_ref().is_some_and(|answer| answer.given > 0);
        if self.wait.is_some() && self.line.queued && !given {
            self.stop_line(now);
        } else {
            self.shown.low |= self.speaks() || self.line.sounds;
        }
    }

    pub(super) fn utterance_end(&mut self, now: Instant) {
        self.hears_dosi(now);
        let utterance = std::mem::take(&mut self.utterance);
        let heard = utterance.text();
        if !heard.is_empty() {
            self.ended_through = self.ended_through.max(utterance.through);
        }
        let text = utterance.own();
        if text.is_empty() || utterance.is_dosis_voice() {
            return self.no_words();
        }
        let over_voice = self.speaks() && !utterance.interrupted;
        if self.obey(&text, utterance.interrupted) {
            return;
        }
        let mut continues = false;
        if over_voice {
            let verdict = judge::judge(&heard, &utterance.dosis());
            if matches!(verdict, Verdict::Acknowledgement | Verdict::Echo) && !self.asks() {
                return self.no_words();
            }
            self.interrupt();
        } else if self.unheard() {
            if judge::judge(&text, "") == Verdict::Acknowledgement {
                return self.no_words();
            }
            self.take_back();
            continues = true;
        }
        if let Some(answer) = &mut self.answer {
            answer.asks = false;
        }
        self.full();
        self.out.push(Action::Send {
            text: text.clone(),
            heard: self.heard.take(),
            continues,
            told: std::mem::take(&mut self.told),
        });
        self.show_words(text, true);
        self.unsent = None;
        // A semantic endpoint has already waited for a pause. Only hold the sound
        // if the local microphone still hears speech, not for a second turn timer.
        self.quiet_until = if self.multilingual {
            self.voice.then_some(now + SETTLE_AFTER)
        } else {
            let until = self.voice_ended.map(|ended| ended + SOUND_AFTER);
            until.filter(|until| *until > now)
        };
        let unheard = continues || self.answer.is_none();
        match &mut self.wait {
            Some(wait) if !continues => wait.unheard = unheard,
            _ => self.think(unheard, now),
        }
    }

    fn no_words(&mut self) {
        self.full();
        self.show_words(String::new(), true);
        self.give();
    }

    /// Carries out what the person says to the talk itself. Says whether it was that.
    fn obey(&mut self, text: &str, interrupted: bool) -> bool {
        let multilingual = || {
            let heard = self.multilingual.then_some(text);
            heard.and_then(judge::multilingual_command)
        };
        let Some(command) = judge::command(text).or_else(multilingual) else {
            return false;
        };
        self.quiet_until = None;
        self.unsent = None;
        match command {
            Command::End => {
                if self.answer.take().is_some_and(|answer| answer.has_sound()) {
                    self.hush();
                }
                self.listen();
                self.out.push(Action::Bye);
            }
            Command::Repeat => {
                if !self.repeat() {
                    return false;
                }
            }
            Command::Stop | Command::Wait if self.asks() => return false,
            Command::Stop => {
                if !interrupted {
                    self.interrupt();
                }
                self.take_back();
            }
            Command::Wait => {
                if self.speaks() {
                    self.interrupt();
                }
                self.no_words();
                return true;
            }
        }
        self.show_words(String::new(), true);
        true
    }

    /// Says the answer again. Says whether there is one.
    fn repeat(&mut self) -> bool {
        self.full();
        let speaks = self.answer.as_ref().map(|answer| !answer.script.is_empty());
        match (speaks, &self.last) {
            (Some(true), _) => self.hush(),
            (None, Some(script)) => {
                self.answer = Some(Answer {
                    script: script.clone(),
                    ended: true,
                    again: true,
                    ..Answer::default()
                });
            }
            _ => return false,
        }
        if let Some(answer) = &mut self.answer {
            answer.waiting = answer.script.reschedule(&mut self.last_sentence, true);
            answer.given = 0;
            answer.sounding.clear();
        }
        self.give();
        true
    }

    fn tell(&mut self, line: &str, now: Instant) {
        self.line.queued = true;
        self.filled = Some((line.to_owned(), now));
        self.out.push(Action::Fill {
            text: line.to_owned(),
        });
    }

    pub(super) fn news(&mut self, line: &str, now: Instant) {
        self.news.retain(|(known, _)| known != line);
        self.news.push_back((line.to_owned(), now));
        self.news.retain_back(MOST_NEWS);
        self.news_at.get_or_insert(now + NEWS_AFTER);
    }

    fn tell_news(&mut self, now: Instant) {
        self.news
            .retain(|(_, since)| now.duration_since(*since) < NEWS_LIFE);
        let quiet = self.shown.phase == TalkPhase::Listening
            && !self.line.queued
            && self.answer.is_none()
            && !self.voice
            && self.words_by.is_none()
            && self.utterance.text().is_empty();
        let news = quiet.then(|| self.news.pop_front()).flatten();
        let again = if news.is_some() { NEWS_GAP } else { NEWS_AFTER };
        self.news_at = (!self.news.is_empty()).then_some(now + again);
        let Some((line, since)) = news else {
            return;
        };
        if self.told.len() == MOST_NEWS {
            self.told.remove(0);
        }
        self.told.push(line.clone());
        self.tell(&line, now);
        self.line.news = Some((line, since));
    }

    fn stop_line(&mut self, now: Instant) {
        if let Some(news) = self.line.news.take() {
            self.told.retain(|told| *told != news.0);
            self.news.push_front(news);
            self.news.truncate(MOST_NEWS);
            self.news_at = Some(now + NEWS_GAP);
        }
        self.hush();
        self.full();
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

    pub(super) fn sent(&mut self, turn: &str) {
        self.awaited.push_back(turn.to_owned());
        self.awaited.retain_back(CUT_MEMORY);
    }

    pub(super) fn accepted(&mut self) {
        if self.quiet_until.is_none() {
            self.out.push(Action::Cue(Cue::Heard));
        }
    }

    fn not_sent(&mut self) {
        if !self.awaited.is_empty() || self.answer.is_some() {
            return;
        }
        self.listen();
        if self.line.queued && !self.line.sounds && self.line.news.is_none() {
            self.hush();
        }
    }

    pub(super) fn unsent(&mut self, line: &str, now: Instant) {
        self.not_sent();
        if self.quiet_until.is_some() {
            self.unsent = Some(line.to_owned());
        } else {
            self.tell(line, now);
        }
    }

    /// Whether the person speaks, or may have spoken.
    fn hears(&self) -> bool {
        self.voice || self.words_by.is_some() || !self.utterance.own().is_empty()
    }

    fn sound_after_words(&mut self, now: Instant) {
        if self.hears() {
            self.quiet_until = Some(now + SETTLE_AFTER);
            return;
        }
        self.quiet_until = None;
        match self.unsent.take() {
            Some(line) => self.tell(&line, now),
            None => self.out.push(Action::Cue(Cue::Heard)),
        }
        self.give();
    }

    pub(super) fn answer_text(
        &mut self,
        turn: &str,
        message: &str,
        more: &str,
        emotion: Option<Emotion>,
        now: Instant,
    ) {
        if self.is_cut(turn) {
            return;
        }
        let answer = self.answer_for(turn, emotion);
        answer.step = None;
        let mut lines = Vec::new();
        if answer.message.as_deref() != Some(message) {
            if answer.message.is_some() {
                lines.extend(answer.spoken.end());
            }
            answer.message = Some(message.to_owned());
        }
        lines.extend(answer.spoken.feed(more));
        answer.settle_at = Some(now + SETTLE_AFTER);
        answer.whole_at = answer.whole_at.map(|_| now + WHOLE_AFTER);
        self.queue(lines);
        self.give();
    }

    pub(super) fn answer_text_end(&mut self, turn: &str, message: &str) {
        let whole = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.is_of(turn) && answer.message.as_deref() == Some(message));
        if whole {
            self.last_words();
        }
    }

    pub(super) fn answer_step(&mut self, turn: &str, id: &str, line: &str, now: Instant) {
        let ours = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.is_of(turn));
        if self.is_cut(turn) || (!ours && self.awaits() != Some(turn)) {
            return;
        }
        let step = Progress {
            id: id.to_owned(),
            line: line.to_owned(),
        };
        if let Some(answer) = self.answer.as_mut().filter(|_| ours) {
            answer.whole_at = Some(now + WHOLE_AFTER);
            if answer.has_sound() || self.wait.is_none() {
                answer.step = Some(step);
                return;
            }
        }
        self.progress(step, now);
    }

    fn progress(&mut self, step: Progress, now: Instant) {
        let Some(wait) = &mut self.wait else {
            return;
        };
        if wait.announced || wait.step.is_some() {
            return;
        }
        let earliest = self.filled.as_ref().map_or(now, |(_, at)| *at + FILL_GAP);
        let due = earliest.max(now + STEP_SETTLES);
        if wait.next.is_some_and(|next| next < due) {
            return;
        }
        wait.next = Some(due);
        wait.step = Some(step);
    }

    pub(super) fn step_ended(&mut self, id: &str) {
        if let Some(answer) = &mut self.answer {
            answer.step.take_if(|step| step.id == id);
        }
        let unsaid = self.line.step.as_deref() == Some(id) && !self.line.sounds;
        if let Some(wait) = &mut self.wait
            && (wait.step.take_if(|step| step.id == id).is_some() || unsaid)
        {
            wait.announced &= !unsaid;
            wait.next = Some(wait.since + FILL_AFTER);
        }
        if unsaid {
            self.hush();
        }
    }

    pub(super) fn answer_question(&mut self, turn: &str, text: &str) {
        if self.is_cut(turn) {
            return;
        }
        let answer = self.answer_for(turn, None);
        let mut lines = answer.spoken.end();
        answer.message = None;
        lines.extend(answer.spoken.feed(text));
        lines.extend(answer.spoken.end());
        answer.asks = true;
        answer.settle_at = None;
        self.queue(lines);
        self.give();
    }

    pub(super) fn answer_ended(&mut self, turn: &str, now: Instant) {
        self.awaited.retain(|awaited| awaited != turn);
        if self.is_cut(turn) {
            return;
        }
        let Some(answer) = self.answer.as_mut().filter(|answer| answer.is_of(turn)) else {
            return self.not_sent();
        };
        let mut lines = answer.spoken.end();
        if lines.is_empty() && answer.script.is_empty() && answer.message.is_some() {
            lines.push(Line {
                written: IN_THE_CHAT.to_owned(),
                said: IN_THE_CHAT.to_owned(),
            });
        }
        answer.ended = true;
        answer.settle_at = None;
        self.queue(lines);
        self.give();
        self.finish_if_done(now);
    }

    pub(super) fn answer_stopped(&mut self, turn: &str, now: Instant) {
        self.awaited.retain(|awaited| awaited != turn);
        if self.is_cut(turn) {
            return;
        }
        if self.answer.take_if(|answer| answer.is_of(turn)).is_some() {
            self.hush();
            self.rest(now);
        } else {
            self.not_sent();
        }
    }

    /// Says whether a sentence of an answer began to sound.
    pub(super) fn sound_started(&mut self, sentence: u64) -> bool {
        if sentence == LINE {
            self.line.sounds = self.line.queued;
            if self.line.sounds
                && let Some(wait) = &mut self.wait
                && wait.unreachable == 0
            {
                wait.next = None;
            }
            return false;
        }
        let Some(answer) = &mut self.answer else {
            return false;
        };
        let Some(line) = answer.script.pending(sentence) else {
            return false;
        };
        if answer.sounding.contains(&sentence) {
            return false;
        }
        answer.sounding.push_back(sentence);
        self.wait = None;
        if answer.sounding.len() == 1 {
            self.shown.saying.clone_from(&line.written);
        }
        self.shown.phase = TalkPhase::Speaking;
        true
    }

    pub(super) fn played(&mut self, sentence: u64, now: Instant) {
        if self.pulse == Some(sentence) || sentence == LINE {
            if sentence == LINE {
                self.line = OwnLine::default();
            } else {
                self.pulse = None;
            }
            if let Some(wait) = &mut self.wait {
                wait.next.get_or_insert(now);
            }
            return;
        }
        let answer = self.answer.as_mut();
        if let Some(line) = answer.and_then(|answer| answer.script.played(sentence)) {
            self.said_last = Some((format!("{}\n{}", line.said, line.written), now));
            self.sounded(sentence, now);
        }
    }

    pub(super) fn failed(&mut self, sentence: u64, now: Instant) {
        if sentence == LINE {
            return self.played(sentence, now);
        }
        let answer = self.answer.as_mut();
        if answer.is_some_and(|answer| answer.script.remove(sentence)) {
            self.sounded(sentence, now);
        }
    }

    /// A sentence is over, and the next one can go to the voice.
    fn sounded(&mut self, sentence: u64, now: Instant) {
        if let Some(answer) = &mut self.answer {
            answer.given = answer.given.saturating_sub(1);
            let before = answer.sounding.front().copied();
            answer.sounding.retain(|id| *id != sentence);
            let next = answer.sounding.front();
            let next = next.filter(|next| Some(**next) != before);
            if let Some(line) = next.and_then(|next| answer.script.pending(*next)) {
                self.shown.saying.clone_from(&line.written);
            }
        }
        self.give();
        self.finish_if_done(now);
        if self.shown.phase == TalkPhase::Speaking
            && let Some(answer) = &mut self.answer
            && !answer.has_sound()
        {
            answer.quiet_at = Some(now + QUIET_AFTER);
        }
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

    /// The answer has nothing more to say for now.
    fn goes_quiet(&mut self, now: Instant) {
        let Some(answer) = &mut self.answer else {
            return;
        };
        if self.shown.phase != TalkPhase::Speaking || answer.has_sound() {
            return;
        }
        if answer.asks {
            return self.listen();
        }
        let step = answer.step.take();
        self.think(false, now);
        if let Some(step) = step {
            self.progress(step, now);
        }
    }

    fn busy(&self) -> bool {
        self.quiet_until.is_some() || self.line.sounds || self.hears()
    }

    /// Says something to a person who waits long.
    fn fill(&mut self, reached: bool, now: Instant) {
        let busy = self.wait.is_some() && self.busy();
        let Some(wait) = &mut self.wait else {
            return;
        };
        wait.check = now + UNREACHED_AFTER;
        if reached && wait.unreachable > 0 {
            wait.unreachable = 0;
            wait.next = Some(now);
        } else if !reached && wait.unreachable == 0 {
            wait.next.get_or_insert(wait.since + UNREACHED_AFTER);
        }
        if wait.next.is_none_or(|next| now < next) {
            return;
        }
        if busy {
            wait.next = Some(now + FILL_GAP);
            return;
        }
        wait.next = None;
        if self.line.queued || self.answer.as_ref().is_some_and(Answer::has_sound) {
            return;
        }
        if !reached {
            if now < wait.since + UNREACHED_AFTER {
                wait.next = Some(wait.since + UNREACHED_AFTER);
                return;
            }
            let line = UNREACHED[usize::from(wait.unreachable > 0)];
            wait.unreachable += 1;
            wait.next = Some(now + still_again(wait.unreachable));
            return self.tell(line, now);
        }
        let text = if let Some(step) = wait.step.take() {
            self.line.step = Some(step.id);
            step.line
        } else if !wait.announced && self.answer.as_ref().is_none_or(|a| a.message.is_none()) {
            self.fillers.take().to_owned()
        } else {
            return;
        };
        wait.announced = true;
        wait.next = Some(now + SOUND_AFTER);
        self.tell(&text, now);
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

    fn interrupt(&mut self) {
        self.quiet_until = None;
        self.unsent = None;
        self.hush();
        if let Some(answer) = self.answer.take()
            && !answer.asks
        {
            if !answer.script.is_empty() && !answer.again {
                self.heard = Some(answer.script.heard());
            }
            if let Some(turn) = answer.turn {
                if !answer.ended {
                    self.out.push(Action::Cut { turn: turn.clone() });
                }
                self.forget(turn);
            }
            if !answer.script.is_empty() {
                self.last = Some(answer.script);
            }
        }
        self.listen();
    }

    /// Takes back what went to Dosi and has no answer that sounded.
    fn take_back(&mut self) {
        if self.answer.take().is_some_and(|answer| answer.given > 0) || self.line.queued {
            self.hush();
        }
        for turn in std::mem::take(&mut self.awaited) {
            if !self.is_cut(&turn) {
                self.out.push(Action::Cut { turn: turn.clone() });
                self.forget(turn);
            }
        }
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

    fn answer_for(&mut self, turn: &str, emotion: Option<Emotion>) -> &mut Answer {
        let answer = self.answer.get_or_insert_default();
        if !answer.is_of(turn) {
            answer.turn = Some(turn.to_owned());
            answer.message = None;
            answer.spoken = Spoken::new(self.multilingual);
            answer.emotion = emotion.filter(|_| self.multilingual);
            answer.asks = false;
            answer.ended = false;
            answer.again = false;
        }
        answer
    }

    fn last_words(&mut self) {
        let Some(answer) = &mut self.answer else {
            return;
        };
        (answer.whole_at, answer.settle_at) = (None, None);
        let lines = answer.spoken.end();
        self.queue(lines);
        self.give();
    }

    fn queue(&mut self, lines: Vec<Line>) {
        let Some(answer) = &mut self.answer else {
            return;
        };
        for line in lines {
            self.last_sentence += 1;
            let (id, emotion) = (self.last_sentence, answer.emotion.take());
            answer.script.add(id, &line.written, &line.said, emotion);
            answer.waiting.push_back((id, line.said, emotion));
        }
    }

    /// Hands the voice the next sentences, unless the person speaks.
    fn give(&mut self) {
        if self.quiet_until.is_some() || self.unheard() && self.hears() {
            return;
        }
        let begins = |answer: &Answer| answer.given == 0 && !answer.waiting.is_empty();
        if self.line.queued
            && !self.line.sounds
            && self.line.news.is_none()
            && self.answer.as_ref().is_some_and(begins)
        {
            self.hush();
            if let Some(wait) = &mut self.wait {
                wait.next = None;
            }
        }
        if let Some(answer) = &mut self.answer {
            while answer.given < AHEAD
                && let Some((sentence, text, emotion)) = answer.waiting.pop_front()
            {
                answer.given += 1;
                self.out.push(Action::Say {
                    sentence,
                    text,
                    emotion,
                });
            }
        }
    }

    fn finish_if_done(&mut self, now: Instant) {
        let done = self
            .answer
            .take_if(|answer| answer.ended && answer.given == 0 && answer.waiting.is_empty());
        let Some(answer) = done else {
            return;
        };
        if !answer.script.is_empty() {
            if answer.again {
                self.heard = None;
            }
            self.last = Some(answer.script);
        }
        self.rest(now);
    }

    /// The answer is over. The person can speak, or waits for the next one.
    fn rest(&mut self, now: Instant) {
        if self.awaited.is_empty() {
            return self.listen();
        }
        self.full();
        self.think(true, now);
    }
}

#[cfg(test)]
mod tests;
