//! What the person says, to Dosi or to the talk itself.

use tokio::time::{Duration, Instant};

use super::{
    Action, Answer, ECHO_AFTER, FILL_ECHO, Floor, LOW_AFTER_NOISE, OVERLAP, SETTLE_AFTER,
    SOUND_AFTER, Utterance, WORDS_AFTER_A_VOICE, WORDS_AFTER_VOICE,
};
use crate::talk::{
    cue::Cue,
    judge::{self, Command, Ending, Verdict},
};

impl Floor {
    /// Whether words are new. Those of an earlier utterance can come once more.
    pub(in crate::talk) fn takes(&mut self, from: f64, to: f64) -> bool {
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

    pub(in crate::talk) fn words(&mut self, done: &str, pending: &str, now: Instant) {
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

    pub(in crate::talk) fn ending(&self) -> Ending {
        judge::ending(&self.utterance.own())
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

    pub(in crate::talk) fn voice(&mut self, speaks: bool, now: Instant) {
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

    /// Whether the person speaks, or may have spoken.
    pub(super) fn hears(&self) -> bool {
        self.voice || self.words_by.is_some() || !self.utterance.own().is_empty()
    }

    pub(in crate::talk) fn utterance_end(&mut self, now: Instant) {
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

    pub(super) fn no_words(&mut self) {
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

    pub(super) fn sound_after_words(&mut self, now: Instant) {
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
}
