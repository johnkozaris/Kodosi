use std::collections::HashMap;

use serde_json::{Value, json};

use super::{Codex, Follows, describe, settings, workers::refresh_children};
use crate::chat::{
    facts::ChatFacts,
    host::{
        MOST_TARGET,
        agent::{failed_note, text, words},
        items::{Items, is_name},
        state::Chat,
    },
    items::ChatBody,
};

pub(super) const MOST_THREADS: usize = 64;

/// Loaded threads include workers and can include more than one conversation.
/// A reply arriving first says nothing about which conversation the person chose.
#[derive(Default)]
pub(super) struct Startup {
    pub(super) pending: Vec<String>,
    pub(super) root: Option<Value>,
}

impl Startup {
    pub(super) fn read(&mut self, id: &str, thread: Option<&Value>) -> Option<Value> {
        let index = self.pending.iter().position(|waiting| waiting == id)?;
        self.pending.swap_remove(index);
        if let Some(thread) = thread.filter(|thread| is_root(thread)) {
            if self.root.is_some() {
                *self = Self::default();
                return None;
            }
            self.root = Some(thread.clone());
        }
        if self.pending.is_empty() {
            self.root.take()
        } else {
            None
        }
    }
}

impl Codex {
    /// Asks about the threads that are open already. One of them is the conversation.
    pub(super) fn find_conversation(&mut self, loaded: &Value) {
        let open = loaded["data"].as_array();
        let Some(open) = open.filter(|_| self.thread.is_none()) else {
            return;
        };
        let pending = match &self.previous_thread {
            Some(previous) if open.iter().any(|id| id == previous.as_str()) => {
                vec![previous.clone()]
            }
            _ if open.len() > 8 || !text(loaded, "nextCursor").is_empty() => return,
            _ => open
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        };
        for id in pending.clone() {
            let params = json!({"threadId": id, "includeTurns": false});
            self.calls
                .ask("thread/read", params, move |codex, chat, _, read| {
                    let thread = read.ok().map(|read| &read["thread"]);
                    if let Some(root) = codex.startup.read(&id, thread) {
                        codex.consider(chat, &root, 0);
                    }
                });
        }
        self.startup = Startup {
            pending,
            root: None,
        };
    }

    pub(super) fn consider(&mut self, chat: &mut Chat, thread: &Value, order: u64) {
        let id = text(thread, "id");
        if id.is_empty() {
            return;
        }
        if self
            .thread
            .as_deref()
            .is_some_and(|parent| text(thread, "parentThreadId") == parent)
            && id.len() <= MOST_TARGET
        {
            let child = self.child(id);
            if let Some(name) =
                words(thread, "agentNickname").or_else(|| words(thread, "agentRole"))
            {
                child.name = name;
            }
            if let Some(model) = words(thread, "model") {
                child.model = model;
            }
            if let Some(shown) = child.shown(id) {
                refresh_children(chat, &[shown]);
            }
        }
        if !is_root(thread) {
            self.pass(id);
            return;
        }
        self.passed.retain(|passed| passed != id);
        if self.selected.is_some_and(|selected| order <= selected) {
            return;
        }
        self.startup = Startup::default();
        self.selected = Some(order);
        if self
            .previous_thread
            .take()
            .is_some_and(|previous| previous != id)
        {
            chat.return_messages();
        }
        if self.thread.as_deref() != Some(id) {
            if let Some(before) = self.thread.replace(id.to_owned()) {
                self.reset_transcript(chat, &before);
                self.reverted_turns.clear();
                self.reverted_by.clear();
                self.default_mode = None;
                chat.change_facts(|facts| {
                    *facts = ChatFacts {
                        agent: facts.agent.take(),
                        limits: std::mem::take(&mut facts.limits),
                        ..ChatFacts::default()
                    };
                });
                let params = json!({"threadId": before});
                self.calls
                    .ask("thread/unsubscribe", params, |_, _, _, _| {});
            }
            let key = crate::chat::facts::draft_key(Self::NAME, Some(id));
            chat.change_facts(|facts| facts.draft_key = key);
            self.follows = Follows::No;
        }
        describe(chat, thread);
        self.follow();
    }

    fn pass(&mut self, thread: &str) {
        if self.passed.iter().any(|passed| passed == thread) {
            return;
        }
        if self.passed.len() >= MOST_THREADS {
            self.passed.pop_front();
        }
        self.passed.push_back(thread.to_owned());
    }

    pub(super) fn look(&mut self, thread: &str) {
        if thread.is_empty() || self.passed.iter().any(|passed| passed == thread) {
            return;
        }
        self.pass(thread);
        self.observed += 1;
        let order = self.observed;
        let params = json!({"threadId": thread, "includeTurns": false});
        self.calls
            .ask("thread/read", params, move |codex, chat, _, read| {
                if let Ok(read) = read {
                    codex.consider(chat, &read["thread"], order);
                }
            });
    }

    pub(super) fn keep_senders(&mut self, chat: &Chat) {
        let senders = chat
            .items()
            .iter()
            .filter_map(|item| match &item.body {
                ChatBody::Person { by: Some(by), .. } => Some((&item.id, by)),
                _ => None,
            })
            .collect::<HashMap<_, _>>();
        for (provider, shown) in self.items.iter() {
            if self.reverted_by.len() >= super::super::MOST_DIALOGUE {
                break;
            }
            if let Some(&by) = senders.get(shown) {
                self.reverted_by.insert(provider.clone(), by.clone());
            }
        }
    }

    pub(super) fn reset_transcript(&mut self, chat: &mut Chat, before: &str) {
        self.calls.drop(|params| text(params, "threadId") == before);
        chat.return_messages();
        chat.reset();
        self.turn = None;
        self.items = Items::default();
        self.last_ended = None;
        self.children.clear();
        self.summary_part = None;
        self.handed = None;
        self.command_tail = None;
        self.plan = None;
        self.now = None;
    }

    pub(super) fn activity_changed(&mut self) {
        match self.follows {
            Follows::No => self.follow(),
            Follows::Asked => self.follows = Follows::RetryAfterReply,
            Follows::RetryAfterReply | Follows::Yes => {}
        }
    }

    pub(super) fn follow(&mut self) {
        let (Follows::No, Some(thread)) = (self.follows, self.thread.clone()) else {
            return;
        };
        self.follows = Follows::Asked;
        let params = json!({"threadId": thread, "excludeTurns": true});
        self.calls
            .ask("thread/resume", params, move |codex, chat, _, resumed| {
                if codex.thread.as_ref() == Some(&thread) {
                    codex.followed(chat, &thread, resumed.ok());
                }
            });
    }

    fn followed(&mut self, chat: &mut Chat, thread: &str, resumed: Option<&Value>) {
        let Some(resumed) = resumed else {
            let again = self.follows == Follows::RetryAfterReply;
            self.follows = Follows::No;
            if again {
                self.follow();
            }
            return;
        };
        self.follows = Follows::Yes;
        if let Some(thread) = resumed.get("thread") {
            describe(chat, thread);
            if text(&thread["status"], "type") == "active" && self.last_ended.is_none() {
                self.turn.get_or_insert_default();
            }
        }
        settings(chat, resumed);
        self.saw_settings(resumed);
        self.load_history(chat, thread, 0, None);
    }

    pub(super) fn plan_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let mask = self.plan_mode.as_ref();
        let model = mask.and_then(|mask| words(mask, "model"));
        let effort = mask.and_then(|mask| mask.get("reasoning_effort")).cloned();
        Some(mode_settings(
            "plan",
            &model.or_else(|| facts.model.clone())?,
            &effort.unwrap_or_else(|| json!(facts.effort)),
        ))
    }

    /// How Codex works when it does not plan.
    pub(super) fn default_settings(&self, chat: &Chat) -> Option<Value> {
        let facts = chat.facts();
        let known = self.default_mode.clone();
        let (model, effort) =
            known.or_else(|| Some((facts.model.clone()?, facts.effort.clone())))?;
        Some(mode_settings("default", &model, &json!(effort)))
    }

    pub(super) fn saw_settings(&mut self, settings: &Value) {
        if text(&settings["collaborationMode"], "mode") == "plan" {
            return;
        }
        if let Some(model) = words(settings, "model") {
            let effort = words(settings, "effort").or_else(|| words(settings, "reasoningEffort"));
            self.default_mode = Some((model, effort));
        }
    }

    pub(super) fn is_ours(&self, params: &Value) -> bool {
        self.thread
            .as_deref()
            .is_some_and(|thread| text(params, "threadId") == thread)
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
                    let error = words(error, "message")
                        .unwrap_or_else(|| text!("That did not work.").to_string());
                    chat.push(at, failed_note(&error, ""));
                }
            });
    }
}

fn mode_settings(mode: &str, model: &str, effort: &Value) -> Value {
    json!({
        "mode": mode,
        "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
    })
}

fn is_root(thread: &Value) -> bool {
    thread["ephemeral"] == false
        && thread["parentThreadId"].is_null()
        && thread.pointer("/source/subAgent").is_none()
}
