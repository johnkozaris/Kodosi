//! The earlier turns of the conversation, one page after the other.

use serde_json::{Value, json};

use super::{Codex, turn::starts_review};
use crate::chat::{
    host::{
        MOST_TEXT,
        json::{list, number, text, words},
        state::{Chat, History},
    },
    items::ChatBody,
    steps::ToolState,
};

pub(super) const HISTORY: usize = 20;

impl Codex {
    pub(super) fn completed_items(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
        let mut missing = Vec::new();
        for item in list(turn, "items") {
            let kind = text(item, "type");
            let Some(shown) = self.items.get(text(item, "id")) else {
                if !matches!(
                    kind,
                    "userMessage" | "contextCompaction" | "subAgentActivity"
                ) {
                    missing.push(item);
                }
                continue;
            };
            let finish = matches!(kind, "agentMessage" | "reasoning" | "plan")
                || (text(item, "status") != "inProgress"
                    && chat.tool(shown).is_some_and(|tool| tool.state.is_open()));
            if !missing.is_empty() && chat.body(shown).is_some() {
                let mut prior = Self::default();
                let rows = missing.drain(..);
                chat.restore_history(|history| {
                    history.before(shown);
                    for row in rows {
                        prior.item(&mut history.chat, row, at, true);
                    }
                });
                if prior.plan.is_some() {
                    self.plan = prior.plan.take();
                }
                self.adopt_history(chat, prior);
            }
            if finish {
                self.item(chat, item, at, true);
            }
        }
        for item in missing {
            self.item(chat, item, at, true);
        }
    }

    /// Loads a page of the turns before, from the newest one on, until the chat has no room for their words.
    pub(super) fn load_history(
        &mut self,
        chat: &Chat,
        thread: &str,
        page: usize,
        cursor: Option<&str>,
    ) {
        let params = json!({
            "threadId": thread,
            "limit": HISTORY,
            "cursor": cursor,
            "itemsView": "full",
            "sortDirection": "desc",
        });
        let thread = thread.to_owned();
        let destination = chat.destination().to_owned();
        self.calls
            .ask("thread/turns/list", params, move |codex, chat, _, turns| {
                if chat.destination() != destination {
                    return;
                }
                if let Ok(turns) = turns {
                    codex.history(chat, turns, page);
                    // Full pages keep progress messages that the summary view omits.
                    let cursor = text(turns, "nextCursor");
                    if !chat.dialogue_full
                        && !cursor.is_empty()
                        && cursor.len() <= MOST_TEXT
                        && list(turns, "data").next().is_some()
                    {
                        return codex.load_history(chat, &thread, page + 1, Some(cursor));
                    }
                }
                codex.reverted_by.clear();
            });
    }

    fn recover_active_turn(&mut self, turns: &[&Value]) {
        // History is newest first. A late page cannot revive an ended turn
        // or substitute an older in-progress turn when the newest is stale.
        let Some(&newest) = turns.first() else {
            return;
        };
        let id = text(newest, "id");
        let root = newest["rootTurnId"].as_str().unwrap_or(id);
        if text(newest, "status") != "inProgress"
            || id.is_empty()
            || self.retired(id)
            || self.retired(root)
        {
            return;
        }
        let mut active = turns
            .iter()
            .copied()
            .filter(|turn| text(turn, "status") == "inProgress");
        if active
            .clone()
            .any(|turn| text(turn, "id") == root && starts_review(turn))
        {
            self.enter_review(root);
        }
        if let Some(known) = &self.turn
            && known.review
        {
            if known.id.is_none()
                && let Some(worker) = active.find(|turn| {
                    let id = text(turn, "id");
                    known.review_root(text(turn, "rootTurnId"))
                        && !id.is_empty()
                        && !known.review_root(id)
                        && !self.retired(id)
                })
            {
                self.identify_turn(worker);
            }
        } else if self.accepts_turn(id) {
            self.identify_turn(newest);
        }
    }

    fn history(&mut self, chat: &mut Chat, result: &Value, page: usize) {
        // The newest comes first.
        let turns = list(result, "data").take(HISTORY).collect::<Vec<_>>();
        if page == 0 {
            self.recover_active_turn(&turns);
        }
        let mut past = Past {
            read: Self {
                reverted_by: std::mem::take(&mut self.reverted_by),
                ..Self::default()
            },
            live: self,
            whole: Vec::new(),
        };
        chat.restore_history(|history| {
            for (place, turn) in turns.iter().enumerate().rev() {
                let next = place.checked_sub(1).map(|newer| turns[newer]);
                if !past.runs_elsewhere(turn, page) && !past.turn(history, turn, next) {
                    break;
                }
            }
        });
        let Past {
            mut read, whole, ..
        } = past;
        for (item, at) in whole {
            self.message(chat, item, at, true);
        }
        if self.plan.is_none() {
            self.plan = read.plan.take();
        }
        self.reverted_by = std::mem::take(&mut read.reverted_by);
        self.adopt_history(chat, read);
    }

    fn adopt_history(&mut self, chat: &mut Chat, prior: Self) {
        self.restore_children(chat, prior.children);
        self.items.adopt(chat, prior.items);
        if self.last_ended.is_none() {
            self.last_ended = prior.last_ended;
        }
    }
}

/// The turns of a page, read apart from the live chat.
struct Past<'chat, 'page> {
    /// What the chat shows already.
    live: &'chat Codex,
    read: Codex,
    /// Messages that stand in the chat as far as somebody heard them, and that the page has whole.
    whole: Vec<(&'page Value, u64)>,
}

impl<'page> Past<'_, 'page> {
    /// A turn that runs, but is not the one that the chat follows.
    fn runs_elsewhere(&self, turn: &Value, page: usize) -> bool {
        runs(turn) && (page != 0 || !self.is_live(turn))
    }

    fn is_live(&self, turn: &Value) -> bool {
        let live = self.live.turn.as_ref();
        live.is_some_and(|live| live.includes(text(turn, "id")))
    }

    /// Adds a turn, with `next` after it. Says no at the turn that the chat follows: it hears the rest.
    fn turn(
        &mut self,
        history: &mut History<'_>,
        turn: &'page Value,
        next: Option<&Value>,
    ) -> bool {
        let at = number(turn, "startedAt").saturating_mul(1000);
        self.read.plan = None;
        // A new thread can first become resumable after local command replies.
        if runs(turn)
            && let Some(tail) = &self.live.command_tail
        {
            history.after(tail);
        }
        let known = self.items(history, turn, at);
        if runs(turn) {
            return true;
        }
        // Only a turn that still runs has a plan to decide about.
        self.read.plan = None;
        if self.is_live(turn) {
            return false;
        }
        if !next.is_some_and(|next| ends_with_its_review(turn, next)) {
            self.ends(history, turn, at, known);
        }
        true
    }

    /// Adds the items that the chat does not show. Says whether it shows one of them already.
    fn items(&mut self, history: &mut History<'_>, turn: &'page Value, at: u64) -> bool {
        let mut known = false;
        let mut items = list(turn, "items").peekable();
        while let Some(item) = items.next() {
            let Some(shown) = self.live.items.get(text(item, "id")) else {
                let last = items.peek().is_none();
                self.item(&mut history.chat, turn, item, at, last);
                continue;
            };
            if let Some(body) = history.after(shown) {
                known = true;
                if matches!(body, ChatBody::Text { live: true, .. })
                    && text(item, "type") == "agentMessage"
                    && (!runs(turn) || item["completedAtMs"].is_u64())
                {
                    self.whole.push((item, at));
                }
            }
        }
        known
    }

    fn item(&mut self, chat: &mut Chat, turn: &Value, item: &Value, at: u64, last: bool) {
        let at = item["startedAtMs"].as_u64().unwrap_or(at);
        let being_written = runs(turn)
            && last
            && item["completedAtMs"].is_null()
            && matches!(text(item, "type"), "agentMessage" | "reasoning");
        let done = !being_written && (!runs(turn) || !runs(item));
        self.read.item(chat, item, at, done);
        // The person stopped this command with its turn.
        if text(turn, "status") == "interrupted"
            && item["exitCode"] == -1
            && let Some(shown) = self.read.items.get(text(item, "id"))
        {
            chat.change_tool(shown, |tool| tool.state = ToolState::Stopped);
        }
    }

    fn ends(&mut self, history: &mut History<'_>, turn: &Value, at: u64, known: bool) {
        if known || self.live.last_ended.as_deref() == Some(text(turn, "id")) {
            return history.after_turn();
        }
        let ended = turn["completedAt"].as_u64();
        let ended = ended.map_or(at, |seconds| seconds.saturating_mul(1000));
        history.chat.finish_open(false, |_, _| true);
        self.read.end_turn(&mut history.chat, turn, ended);
        self.read.last_ended = words(turn, "id");
    }
}

fn runs(turn: &Value) -> bool {
    text(turn, "status") == "inProgress"
}

/// A review works in a turn of its own. When that one is stopped, the review around it ends for the person.
fn ends_with_its_review(turn: &Value, next: &Value) -> bool {
    text(turn, "status") == "interrupted"
        && !text(next, "id").is_empty()
        && text(turn, "rootTurnId") == text(next, "id")
        && starts_review(next)
}
