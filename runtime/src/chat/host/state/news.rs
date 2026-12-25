//! What is new to the viewers of a chat. It follows from the chat and from what they know of it.

use std::collections::HashMap;

use super::{Chat, ChatBody, ChatClip, ChatFacts, ChatSnapshot, MOST_OUTPUT};
use crate::{
    agents::Agent,
    chat::{
        ChatChange, ChatUpdate,
        host::{cut::units, state::rows},
    },
};

/// What is new of an item.
pub(super) enum News {
    New,
    Changed,
    /// More words, and how the whole is cut with them.
    Grown(String, Option<ChatClip>),
}

impl News {
    /// Remembers more words of an item. What a command printed comes with all that is left of it,
    /// because its middle can be cut.
    pub(super) fn grow(
        news: &mut HashMap<String, Self>,
        id: &str,
        more: &str,
        printed: Option<(&str, Option<ChatClip>)>,
    ) {
        let news = news
            .entry(id.to_owned())
            .or_insert_with(|| Self::Grown(String::new(), None));
        let Self::Grown(text, cut) = news else {
            return;
        };
        let (whole, clip) = printed.map_or((None, None), |(whole, clip)| (Some(whole), clip));
        let both = cut.as_ref().zip(clip.as_ref());
        if let Some(whole) = whole
            && (both.is_some_and(|(cut, clip)| cut.head != clip.head)
                || text.len() + more.len() > MOST_OUTPUT)
        {
            whole.clone_into(text);
            *cut = Some(ChatClip {
                head: 0,
                tail: units(whole),
                separator: String::new(),
            });
            return;
        }
        text.push_str(more);
        if clip.is_some() {
            *cut = clip;
        } else if let Some(cut) = cut {
            cut.tail += units(more);
        }
    }
}

impl Chat {
    pub(super) fn changed(&mut self, id: &str) {
        let news = self.news.entry(id.to_owned()).or_insert(News::Changed);
        if matches!(news, News::Grown(..)) {
            *news = News::Changed;
        }
    }

    pub(in crate::chat::host) fn snapshot(&self) -> ChatSnapshot {
        let beside = self.beside_items();
        ChatSnapshot {
            items: self.items.clone(),
            rows: rows::rows(&self.items, beside.state),
            ..beside
        }
    }

    fn beside_items(&self) -> ChatSnapshot {
        let (helpers, background) = self.helpers();
        ChatSnapshot {
            destination: self.destination.clone(),
            revision: self.told.revision,
            state: self.state(),
            now: self.now().cloned(),
            facts: self.shown_facts(background),
            items: Vec::new(),
            rows: Vec::new(),
            asks: self.asks.shown(),
            queued: self.queue.shown(),
            tasks: self.tasks.clone(),
            helpers,
            commands: self.commands.clone(),
            settings: self.settings.clone(),
            peers: self.peers.clone(),
        }
    }

    /// The agent counts the commands that it runs in the background, or their steps do.
    fn shown_facts(&self, background: u32) -> ChatFacts {
        let facts = &self.facts;
        let agent = facts.agent.as_deref().and_then(Agent::named);
        ChatFacts {
            background: background.max(facts.background),
            model_name: agent.and_then(|agent| agent.model_name(facts.model.as_deref()?)),
            ..facts.clone()
        }
    }

    /// Whether the viewers only miss more words of what they have.
    pub(in crate::chat::host) fn only_grew(&self) -> bool {
        !self.news.is_empty()
            && self.gone.is_empty()
            && self.destination == self.told.destination
            && self
                .news
                .values()
                .all(|news| matches!(news, News::Grown(..)))
            && self.other_news().is_empty()
    }

    /// The update that brings the viewers up to date.
    pub(in crate::chat::host) fn take(&mut self) -> Option<ChatUpdate> {
        if self
            .news
            .values()
            .any(|news| !matches!(news, News::Grown(..)))
        {
            self.trim();
        }
        let mut changes = Vec::new();
        if self.destination != self.told.destination {
            changes.push(ChatChange::Reset {
                destination: self.destination.clone(),
            });
            // An app forgets these with it.
            self.told.rows.clear();
            self.told.asks.clear();
            self.told.tasks.clear();
            self.told.helpers.clear();
        }
        self.item_news(&mut changes);
        changes.extend(self.other_news());
        if changes.is_empty() {
            return None;
        }
        let mut rows = std::mem::take(&mut self.told.rows);
        let outline = rows::outline(&mut rows, &self.items, self.state());
        self.told = ChatSnapshot {
            revision: self.told.revision + 1,
            rows,
            ..self.beside_items()
        };
        Some(ChatUpdate {
            revision: self.told.revision,
            changes,
            outline,
        })
    }

    /// The news of the items, in an order in which an app can follow them.
    fn item_news(&mut self, changes: &mut Vec<ChatChange>) {
        changes.extend(self.gone.drain(..).map(|id| ChatChange::Remove { id }));
        if self.news.is_empty() {
            return;
        }
        let known = |id: &String| !matches!(self.news.get(id), Some(News::New));
        let end = self.items.iter().rposition(|item| known(&item.id));
        let end = end.map_or(0, |last| last + 1);
        for (index, item) in self.items.iter().enumerate() {
            let Some(news) = self.news.remove(&item.id) else {
                continue;
            };
            let id = item.id.clone();
            let change = match news {
                News::New if index < end => {
                    if let Some(ChatChange::Insert { index: from, items }) = changes.last_mut()
                        && *from as usize + items.len() == index
                    {
                        items.push(item.clone());
                        continue;
                    }
                    ChatChange::Insert {
                        index: index as u32,
                        items: vec![item.clone()],
                    }
                }
                News::New | News::Changed => ChatChange::Item { item: item.clone() },
                News::Grown(text, clip) if matches!(item.body, ChatBody::Tool { .. }) => {
                    ChatChange::ToolText { id, text, clip }
                }
                News::Grown(text, _) => ChatChange::Text { id, text },
            };
            changes.push(change);
        }
    }

    /// The news of everything beside the items.
    fn other_news(&self) -> Vec<ChatChange> {
        let told = &self.told;
        let (helpers, background) = self.helpers();
        let (asks, queued) = (self.asks.shown(), self.queue.shown());
        let facts = Box::new(self.shown_facts(background));
        let (state, now) = (self.state(), self.now());
        let mut changes = Vec::new();
        if asks != told.asks {
            changes.push(ChatChange::Asks { asks });
        }
        if queued != told.queued {
            changes.push(ChatChange::Queued { queued });
        }
        if helpers != told.helpers {
            changes.push(ChatChange::Helpers { helpers });
        }
        if self.tasks != told.tasks {
            let tasks = self.tasks.clone();
            changes.push(ChatChange::Tasks { tasks });
        }
        if self.commands != told.commands {
            let commands = self.commands.clone();
            changes.push(ChatChange::Commands { commands });
        }
        if self.settings != told.settings {
            let settings = self.settings.clone();
            changes.push(ChatChange::Settings { settings });
        }
        if self.peers != told.peers {
            let peers = self.peers.clone();
            changes.push(ChatChange::Peers { peers });
        }
        if *facts != told.facts {
            changes.push(ChatChange::Facts { facts });
        }
        if state != told.state || now != told.now.as_ref() {
            let now = now.cloned();
            changes.push(ChatChange::State { state, now });
        }
        changes
    }
}
