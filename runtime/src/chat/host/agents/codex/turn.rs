//! The turn of Codex: which one runs, what holds it up, and how it ends.

use serde_json::{Value, json};

use super::{Codex, refused, threads::Follows};
use crate::chat::{
    host::{
        MOST_TARGET,
        agents::{
            bodies::{failed_note, own_words},
            items::is_name,
        },
        asks::Ask,
        json::{list, number, text, words},
        state::Chat,
    },
    items::{ChatBody, TurnEnd},
    questions::AskBody,
    steps::{ToolDetail, ToolState},
};

/// The turn that runs.
#[derive(Default)]
pub(super) struct Turn {
    pub(super) id: Option<String>,
    pub(super) root: Option<String>,
    pub(super) review: bool,
    pub(super) stopped: bool,
    pub(super) refuses_messages: bool,
    pub(super) pause: Option<Pause>,
}

pub(super) enum Pause {
    Sleep(String),
    Retry,
}

impl Turn {
    pub(super) fn review_root(&self, id: &str) -> bool {
        self.review && self.root.as_deref() == Some(id)
    }

    pub(super) fn includes(&self, id: &str) -> bool {
        self.id.as_deref() == Some(id) || self.review_root(id)
    }

    pub(super) fn observe_pause(&mut self, method: &str, params: &Value) {
        match method {
            "error" if params["willRetry"] == true => self.pause = Some(Pause::Retry),
            "item/started" if text(&params["item"], "type") == "sleep" => {
                let id = text(&params["item"], "id");
                if !id.is_empty() && id.len() <= MOST_TARGET {
                    self.pause = Some(Pause::Sleep(id.to_owned()));
                }
            }
            "item/completed" => {
                let item = &params["item"];
                if matches!(&self.pause, Some(Pause::Sleep(id)) if id == text(item, "id"))
                    || text(item, "type") == "agentMessage"
                {
                    self.pause = None;
                }
            }
            "item/started"
            | "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/reasoning/summaryTextDelta"
            | "turn/plan/updated" => self.pause = None,
            _ => {}
        }
    }
}

impl Codex {
    /// How the conversation is. The start and the end of a turn say it too, once Codex sends the turns.
    pub(super) fn status_changed(&mut self, status: &str) {
        if status == "active" {
            if self.turn.is_none() || self.follows == Follows::No {
                self.activity_changed();
            }
            self.turn.get_or_insert_default();
        } else if self.follows != Follows::Yes {
            let ended = self.turn.take().is_some();
            if ended && status == "idle" {
                self.activity_changed();
            }
        }
    }

    pub(super) fn retired(&self, id: &str) -> bool {
        self.last_ended.as_deref() == Some(id) || self.reverted_turns.iter().any(|turn| turn == id)
    }

    pub(super) fn accepts_turn(&self, id: &str) -> bool {
        id.is_empty()
            || (!self.retired(id)
                && self.turn.as_ref().is_none_or(|turn| {
                    (turn.id.is_none() && turn.root.is_none()) || turn.includes(id)
                }))
    }

    pub(super) fn turn_started(&mut self, chat: &mut Chat, turn: &Value) {
        if self.retired(text(turn, "id")) || self.retired(text(turn, "rootTurnId")) {
            return;
        }
        if let Some(active) = &self.turn {
            if active.review_root(text(turn, "id")) {
                return;
            }
            if !active.review_root(text(turn, "rootTurnId")) {
                self.turn = None;
            }
        }
        self.identify_turn(turn);
        self.now = None;
        self.summary_part = None;
        self.plan = None;
        self.asks_there = false;
        chat.queue.rests = false;
        let plan = |ask: &Ask| matches!(ask.body, AskBody::Plan { .. });
        chat.end_ask(plan, |_| (ToolState::Done, None));
    }

    /// Something of this turn runs, so it is the one that works.
    pub(super) fn works_in(&mut self, turn: Option<String>) {
        if let Some(turn) = turn {
            let active = self.turn.get_or_insert_default();
            if !active.review_root(&turn) {
                active.id = Some(turn);
            }
        }
    }

    pub(super) fn identify_turn(&mut self, turn: &Value) {
        let active = self.turn.get_or_insert_default();
        let waiting = active.review && active.stopped && active.id.is_none();
        active.id = words(turn, "id");
        if let Some(root) = words(turn, "rootTurnId") {
            active.root = Some(root).filter(|root| Some(root) != active.id.as_ref());
        }
        if waiting {
            self.interrupt();
        }
    }

    pub(super) fn enter_review(&mut self, root: &str) {
        if !is_name(root) || self.retired(root) {
            return;
        }
        // The root delivers results, but only its worker accepts turn/interrupt.
        // A root turn/started can arrive before we learn this is a review.
        let turn = self.turn.get_or_insert_default();
        if turn.id.as_deref() == Some(root) {
            turn.id = None;
        } else if turn
            .root
            .as_deref()
            .or(turn.id.as_deref())
            .is_some_and(|known| known != root)
        {
            return;
        }
        turn.root = Some(root.to_owned());
        turn.review = true;
    }

    /// The review is over. Its root brings the result, also when nobody heard here how it began.
    pub(super) fn leave_review(&mut self, root: &str) {
        if let Some(active) = &mut self.turn
            && active.root.as_deref() == Some(root)
        {
            active.review = true;
        }
    }

    pub(super) fn turn_completed(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
        let id = text(turn, "id");
        if !self.accepts_turn(id) {
            return;
        }
        self.last_ended = words(turn, "id");
        self.completed_items(chat, turn, at);
        self.end_turn(chat, turn, at);
        if let Some(read) = self.handed.take_if(|handed| !handed.asks) {
            chat.queue.remove(&read.queued);
        }
        self.offer_plan(chat, turn);
    }

    pub(super) fn end_turn(&mut self, chat: &mut Chat, turn: &Value, at: u64) {
        let stopped = self.turn.take().is_some_and(|turn| turn.stopped);
        self.now = None;
        let end = match text(turn, "status") {
            "interrupted" => TurnEnd::Stopped,
            "failed" => TurnEnd::Failed,
            _ => TurnEnd::Done,
        };
        let cancelling = stopped && end == TurnEnd::Stopped;
        let mut cancelled = Vec::new();
        // Codex lets a command run on after its turn. Only a stop in the chat ends it too.
        chat.finish_open(!stopped, |id, tool| {
            if tool.in_background() {
                return false;
            }
            if cancelling && matches!(tool.detail, Some(ToolDetail::Command { .. })) {
                cancelled.push(id.to_owned());
            }
            true
        });
        if cancelling {
            self.end_commands(&cancelled);
        }
        if end == TurnEnd::Failed {
            let error = turn.pointer("/error/message").and_then(Value::as_str);
            chat.push(at, failed_note(own_words(""), error.unwrap_or_default()));
        }
        let ms = number(turn, "durationMs");
        chat.push(at, ChatBody::Turn { end, ms });
        chat.close_asks(|_| true);
    }

    /// Ends the commands that a stopped turn leaves behind.
    fn end_commands(&mut self, shown: &[String]) {
        let items = self.items.iter().filter(|(_, item)| shown.contains(item));
        let ended = items.map(|(id, _)| id.clone()).collect::<Vec<_>>();
        let Some(thread) = self.thread.clone().filter(|_| !ended.is_empty()) else {
            return;
        };
        let method = "thread/backgroundTerminals/list";
        let params = json!({"threadId": thread});
        self.calls.ask(method, params, move |codex, _, _, open| {
            if codex.thread.as_ref() != Some(&thread) {
                return;
            }
            let open = open.into_iter().flat_map(|open| list(open, "data"));
            for process in open.filter(|open| ended.iter().any(|id| id == text(open, "itemId"))) {
                let Some(process) = words(process, "processId") else {
                    continue;
                };
                let method = "thread/backgroundTerminals/terminate";
                let params = json!({"threadId": thread, "processId": process});
                codex.calls.ask(method, params, |_, _, _, _| {});
            }
        });
    }

    /// Stops the turn that runs, as soon as Codex can be told which one that is.
    pub(super) fn interrupt(&mut self) {
        let (Some(thread), Some(turn)) = (&self.thread, &mut self.turn) else {
            return;
        };
        turn.stopped = true;
        let Some(id) = turn.id.clone() else {
            return;
        };
        let params = json!({"threadId": thread, "turnId": id});
        self.calls
            .ask("turn/interrupt", params, move |codex, chat, at, reply| {
                if let Err(error) = reply
                    && let Some(turn) = &mut codex.turn
                    && turn.stopped
                    && turn.id.as_ref() == Some(&id)
                {
                    turn.stopped = false;
                    chat.push(at, refused(error));
                }
            });
    }
}

pub(super) fn starts_review(turn: &Value) -> bool {
    list(turn, "items").any(|item| text(item, "type") == "enteredReviewMode")
}
