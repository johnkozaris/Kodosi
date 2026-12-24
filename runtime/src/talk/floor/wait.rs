//! What the talk itself says: that Dosi works on, or that a session has news.

use tokio::time::{Duration, Instant};

use super::{
    Action, Answer, FILL_AFTER, FILL_GAP, Floor, MOST_NEWS, NEWS_AFTER, NEWS_GAP, NEWS_LIFE,
    Progress, SOUND_AFTER, STEP_SETTLES, STILL_AGAIN, UNREACHED_AFTER,
};
use crate::{protocol::TalkPhase, talk::fillers::UNREACHED};

/// How long until the person hears the same again, after they heard it so many times.
fn still_again(times: u32) -> Duration {
    STILL_AGAIN * 2_u32.pow(times.saturating_sub(1).min(3))
}

impl Floor {
    pub(super) fn tell(&mut self, line: &str, now: Instant) {
        self.line.queued = true;
        self.filled = Some((line.to_owned(), now));
        self.out.push(Action::Fill {
            text: line.to_owned(),
        });
    }

    pub(in crate::talk) fn news(&mut self, line: &str, now: Instant) {
        self.news.retain(|(known, _)| known != line);
        self.news.push_back((line.to_owned(), now));
        self.news.retain_back(MOST_NEWS);
        self.news_at.get_or_insert(now + NEWS_AFTER);
    }

    pub(super) fn tell_news(&mut self, now: Instant) {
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

    pub(super) fn stop_line(&mut self, now: Instant) {
        if let Some(news) = self.line.news.take() {
            self.told.retain(|told| *told != news.0);
            self.news.push_front(news);
            self.news.truncate(MOST_NEWS);
            self.news_at = Some(now + NEWS_GAP);
        }
        self.hush();
        self.full();
    }

    pub(super) fn progress(&mut self, step: Progress, now: Instant) {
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

    pub(in crate::talk) fn step_ended(&mut self, id: &str) {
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

    pub(super) fn busy(&self) -> bool {
        self.quiet_until.is_some() || self.line.sounds || self.hears()
    }

    /// Says something to a person who waits long.
    pub(super) fn fill(&mut self, reached: bool, now: Instant) {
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
}
