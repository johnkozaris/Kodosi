//! What Dosi says.

use tokio::time::Instant;

use super::{
    AHEAD, Action, Answer, CUT_MEMORY, Floor, OwnLine, Progress, QUIET_AFTER, SETTLE_AFTER,
    WHOLE_AFTER,
};
use crate::{
    protocol::TalkPhase,
    speech::Emotion,
    talk::{
        cue::Cue,
        fillers::IN_THE_CHAT,
        spoken::{Line, Spoken},
        voice::LINE,
    },
};

impl Floor {
    pub(in crate::talk) fn sent(&mut self, turn: &str) {
        self.awaited.push_back(turn.to_owned());
        self.awaited.retain_back(CUT_MEMORY);
    }

    pub(in crate::talk) fn accepted(&mut self) {
        if self.quiet_until.is_none() {
            self.out.push(Action::Cue(Cue::Heard));
        }
    }

    pub(super) fn not_sent(&mut self) {
        if !self.awaited.is_empty() || self.answer.is_some() {
            return;
        }
        self.listen();
        if self.line.queued && !self.line.sounds && self.line.news.is_none() {
            self.hush();
        }
    }

    pub(in crate::talk) fn unsent(&mut self, line: &str, now: Instant) {
        self.not_sent();
        if self.quiet_until.is_some() {
            self.unsent = Some(line.to_owned());
        } else {
            self.tell(line, now);
        }
    }

    pub(in crate::talk) fn answer_text(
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

    pub(in crate::talk) fn answer_text_end(&mut self, turn: &str, message: &str) {
        let whole = self
            .answer
            .as_ref()
            .is_some_and(|answer| answer.is_of(turn) && answer.message.as_deref() == Some(message));
        if whole {
            self.last_words();
        }
    }

    pub(in crate::talk) fn answer_step(&mut self, turn: &str, id: &str, line: &str, now: Instant) {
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

    pub(in crate::talk) fn answer_question(&mut self, turn: &str, text: &str) {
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

    pub(in crate::talk) fn answer_ended(&mut self, turn: &str, now: Instant) {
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

    pub(in crate::talk) fn answer_stopped(&mut self, turn: &str, now: Instant) {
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

    pub(super) fn last_words(&mut self) {
        let Some(answer) = &mut self.answer else {
            return;
        };
        (answer.whole_at, answer.settle_at) = (None, None);
        let lines = answer.spoken.end();
        self.queue(lines);
        self.give();
    }

    pub(super) fn queue(&mut self, lines: Vec<Line>) {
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
    pub(super) fn give(&mut self) {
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

    /// Says whether a sentence of an answer began to sound.
    pub(in crate::talk) fn sound_started(&mut self, sentence: u64) -> bool {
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

    pub(in crate::talk) fn played(&mut self, sentence: u64, now: Instant) {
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

    pub(in crate::talk) fn failed(&mut self, sentence: u64, now: Instant) {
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

    /// The answer has nothing more to say for now.
    pub(super) fn goes_quiet(&mut self, now: Instant) {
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
