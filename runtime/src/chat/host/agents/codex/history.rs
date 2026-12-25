//! The earlier turns of the conversation, one page after the other.

use serde_json::{Value, json};

use super::{Codex, turn::starts_review};
use crate::chat::{
    host::{
        MOST_TEXT,
        json::{list, number, text, words},
        state::Chat,
    },
    items::ChatBody,
    steps::{ChatTool, ToolState},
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
        let mut prior = Self {
            reverted_by: std::mem::take(&mut self.reverted_by),
            ..Self::default()
        };
        let mut current = false;
        let mut finished = Vec::new();
        chat.restore_history(|history| {
            let mut turns = list(result, "data").take(HISTORY).collect::<Vec<_>>();
            if page == 0 {
                self.recover_active_turn(&turns);
            }
            while let Some(turn) = turns.pop() {
                let active = text(turn, "status") == "inProgress";
                let id = text(turn, "id");
                if active
                    && (page != 0 || !self.turn.as_ref().is_some_and(|known| known.includes(id)))
                {
                    continue;
                }
                prior.plan = None;
                current = active;
                // A new thread can first become resumable after local command replies.
                if current && let Some(tail) = &self.command_tail {
                    history.after(tail);
                }
                let at = number(turn, "startedAt").saturating_mul(1000);
                let mut overlap = false;
                let mut items = list(turn, "items").peekable();
                while let Some(item) = items.next() {
                    if let Some(shown) = self.items.get(text(item, "id")) {
                        if let Some(body) = history.after(shown) {
                            overlap = true;
                            if matches!(body, ChatBody::Text { live: true, .. })
                                && text(item, "type") == "agentMessage"
                                && (!active || item["completedAtMs"].is_u64())
                            {
                                finished.push((item, at));
                            }
                        }
                        continue;
                    }
                    let at = item["startedAtMs"].as_u64().unwrap_or(at);
                    let streaming = current
                        && items.peek().is_none()
                        && item["completedAtMs"].is_null()
                        && matches!(text(item, "type"), "agentMessage" | "reasoning");
                    let done = !streaming && (!active || text(item, "status") != "inProgress");
                    prior.item(&mut history.chat, item, at, done);
                    // The person stopped this command with its turn.
                    if text(turn, "status") == "interrupted"
                        && item["exitCode"] == -1
                        && let Some(shown) = prior.items.get(text(item, "id"))
                    {
                        let stopped = |tool: &mut ChatTool| tool.state = ToolState::Stopped;
                        history.chat.change_tool(shown, stopped);
                    }
                }
                if active {
                    continue;
                }
                if self.turn.as_ref().is_some_and(|turn| turn.includes(id)) {
                    return;
                }
                if text(turn, "status") == "interrupted"
                    && let Some(next) = turns.last()
                    && text(turn, "rootTurnId") == text(next, "id")
                    && !text(next, "id").is_empty()
                    && starts_review(next)
                {
                    continue;
                }
                if overlap || self.last_ended.as_deref() == Some(id) {
                    history.after_turn();
                    continue;
                }
                let ended = turn["completedAt"]
                    .as_u64()
                    .map_or(at, |seconds| seconds.saturating_mul(1000));
                history.chat.finish_open(false, |_, _| true);
                prior.end_turn(&mut history.chat, turn, ended);
                prior.last_ended = words(turn, "id");
            }
        });
        for (item, at) in finished {
            self.message(chat, item, at, true);
        }
        if current && self.plan.is_none() {
            self.plan = prior.plan.take();
        }
        self.reverted_by = std::mem::take(&mut prior.reverted_by);
        self.adopt_history(chat, prior);
    }

    fn adopt_history(&mut self, chat: &mut Chat, prior: Self) {
        self.restore_children(chat, prior.children);
        self.items.adopt(chat, prior.items);
        if self.last_ended.is_none() {
            self.last_ended = prior.last_ended;
        }
    }
}
