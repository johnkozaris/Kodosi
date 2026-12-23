use std::{collections::BTreeSet, path::Path, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use super::{Runtime, entry::continues, saver::Saver};
use crate::{
    Error, Result,
    protocol::{ChatDraft, ConnectionState, SessionEntry, SessionKind},
};

const MOST_DRAFTS: usize = 32;
// Leave room in the settings file for JSON escaping and identities.
const MOST_TEXT: usize = 128 * 1024;

#[derive(Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Key {
    account: String,
    session: String,
    kind: SessionKind,
    owner: Option<String>,
    host: Option<String>,
    conversation: String,
}

impl Key {
    fn follows(&self, user: Option<&str>, entry: &SessionEntry) -> bool {
        self.account == user.unwrap_or_default()
            && self.kind == entry.kind
            && continues(
                entry,
                &self.session,
                self.owner.as_deref(),
                self.host.as_deref(),
            )
    }

    fn has_conversation_of(&self, other: &Self) -> bool {
        self.conversation == other.conversation
            && self.account == other.account
            && self.kind == other.kind
            && self.owner == other.owner
            && self.host == other.host
    }
}

impl Runtime {
    pub(super) fn draft_key(&self, session: &str, conversation: &str) -> Result<Key> {
        let entry = self
            .session_entries()
            .find(|entry| {
                entry.id == session
                    && entry.connection_state != ConnectionState::Blocked
                    && !entry.hidden
            })
            .ok_or(Error::NotFound)?;
        let remote = entry.kind == SessionKind::Remote;
        if remote && (entry.owner_user_id.is_none() || entry.host_device_id.is_none()) {
            return Err(Error::Stale);
        }
        Ok(Key {
            account: self.scope.user.clone().unwrap_or_default(),
            session: entry.id.clone(),
            kind: entry.kind,
            owner: entry.owner_user_id.clone().filter(|_| remote),
            host: entry.host_device_id.clone().filter(|_| remote),
            conversation: conversation.to_owned(),
        })
    }

    pub(super) fn unsent_message(&mut self, pipe: Uuid, conversation: &str) -> ChatDraft {
        self.pipes
            .get(&pipe)
            .map(|kept| kept.session.to_string())
            .and_then(|session| self.unsent_in(&session, conversation))
            .unwrap_or_default()
    }

    fn unsent_in(&mut self, session: &str, conversation: &str) -> Option<ChatDraft> {
        let key = self.draft_key(session, conversation).ok()?;
        let listed = self
            .session_entries()
            .map(|entry| entry.id.clone())
            .collect();
        self.drafts.adopt(&key, &listed);
        self.drafts.get(&key).cloned()
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    key: Key,
    draft: ChatDraft,
}

fn size(draft: &ChatDraft) -> usize {
    draft.text.len() + draft.quote.as_ref().map_or(0, String::len)
}

pub(super) struct Drafts {
    entries: Vec<Saved>,
    saver: Saver,
    pub(super) due: Option<Instant>,
}

impl Drafts {
    pub(super) fn load(root: &Path) -> Self {
        let (entries, saver) = Saver::load(root.join("chat-drafts.json"), "unsent chat drafts");
        Self {
            entries,
            saver,
            due: None,
        }
    }

    pub(super) fn get(&self, key: &Key) -> Option<&ChatDraft> {
        self.entries
            .iter()
            .rev()
            .find(|saved| saved.key == *key)
            .map(|saved| &saved.draft)
    }

    // Dictation can finish after the editor has moved on. Only this store still has the
    // latest text and quote of the old conversation.
    pub(super) fn append(&mut self, key: Key, words: &str) {
        if words.is_empty() {
            return;
        }
        let mut draft = self.get(&key).cloned().unwrap_or_default();
        if !draft.text.is_empty() && !draft.text.ends_with('\n') {
            draft.text.push('\n');
        }
        if size(&draft) + words.len() > crate::chat::MOST_MESSAGE {
            return;
        }
        draft.text.push_str(words);
        draft.literal |= draft.text.trim_start().starts_with('/');
        self.put(key, &draft, None);
    }

    // A receipt that outlives the editor may clear only the draft it submitted.
    // An oversized edit is not a request to delete the last saved copy.
    pub(super) fn put(&mut self, key: Key, draft: &ChatDraft, expected: Option<&ChatDraft>) {
        let saved = self.get(&key);
        let length = size(draft);
        if length > crate::chat::MOST_MESSAGE
            || saved == Some(draft)
            || (expected.is_some() && saved != expected)
        {
            return;
        }
        let before = self.entries.len();
        self.entries.retain(|saved| saved.key != key);
        if length == 0 {
            if before != self.entries.len() {
                self.save();
            }
            return;
        }
        self.entries.push(Saved {
            key,
            draft: draft.clone(),
        });
        let mut bytes = 0;
        let keep = self
            .entries
            .iter()
            .rev()
            .take(MOST_DRAFTS)
            .take_while(|saved| {
                bytes += size(&saved.draft);
                bytes <= MOST_TEXT
            })
            .count();
        self.entries.drain(..self.entries.len() - keep);
        self.due
            .get_or_insert_with(|| Instant::now() + Duration::from_millis(350));
    }

    pub(super) fn follow(&mut self, user: Option<&str>, entries: &[SessionEntry]) {
        if self.entries.is_empty() {
            return;
        }
        let mut changed = false;
        for entry in entries.iter().filter(|entry| entry.restored_from.is_some()) {
            for saved in &mut self.entries {
                if saved.key.follows(user, entry) {
                    saved.key.session.clone_from(&entry.id);
                    changed = true;
                }
            }
        }
        if changed {
            self.save();
        }
    }

    // A session names only the one before it. A device that was off while the computer restarted
    // twice still knows the conversation, and whose computer it is on.
    fn adopt(&mut self, key: &Key, listed: &BTreeSet<String>) {
        if self.get(key).is_some() {
            return;
        }
        let left = self.entries.iter_mut().rev().find(|saved| {
            saved.key.has_conversation_of(key) && !listed.contains(&saved.key.session)
        });
        if let Some(saved) = left {
            saved.key.session.clone_from(&key.session);
            self.save();
        }
    }

    pub(super) fn forget(&mut self, session: &str) {
        let before = self.entries.len();
        self.entries.retain(|saved| saved.key.session != session);
        if before != self.entries.len() {
            self.save();
        }
    }

    fn save(&mut self) {
        self.due = None;
        self.saver.save_json(&self.entries);
    }

    pub(super) fn flush(&mut self) {
        if self.due.is_some() {
            self.save();
        }
    }

    pub(super) async fn saved(&mut self) {
        self.flush();
        self.saver.saved().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        network::RemoteSession,
        runtime::{
            remotes::Remote,
            tests::{registry_fixture, remote_session},
        },
    };

    fn list(runtime: &mut Runtime, id: Uuid, before: Option<Uuid>) -> SessionEntry {
        let listed = RemoteSession {
            owner_user_id: "ana".into(),
            host_device_id: "studio".into(),
            restored_from: before,
            ..remote_session(id, Uuid::now_v7())
        };
        let remote = Remote::new(listed, None);
        let entry = runtime.remote_entry(&remote);
        runtime.remotes.insert(id, remote);
        entry
    }

    #[tokio::test]
    async fn only_the_same_conversation_on_a_verified_restart_recovers_unsent_text() {
        let (mut runtime, root) = registry_fixture();
        let data = root.path().join("core");
        let id = Uuid::now_v7();
        let next = Uuid::now_v7();
        list(&mut runtime, id, None);
        let key = runtime.draft_key(&id.to_string(), "one").unwrap();
        let mut draft = ChatDraft {
            text: "/review\n  keep this\n".into(),
            literal: true,
            quote: None,
        };
        runtime.drafts.put(key, &draft, None);
        runtime.drafts.saved().await;
        let mut again = Drafts::load(&data);
        let mut restart = list(&mut runtime, next, Some(id));
        let key = runtime.draft_key(&next.to_string(), "one").unwrap();
        again.follow(Some("other"), std::slice::from_ref(&restart));
        restart.host_device_id = Some("elsewhere".into());
        again.follow(None, std::slice::from_ref(&restart));
        restart.host_device_id = Some("studio".into());
        restart.owner_user_id = Some("other".into());
        again.follow(None, std::slice::from_ref(&restart));
        assert!(again.get(&key).is_none());
        restart.owner_user_id = Some("ana".into());
        again.follow(None, &[restart]);
        assert_eq!(again.get(&key), Some(&draft));
        assert!(
            again
                .get(&runtime.draft_key(&next.to_string(), "two").unwrap())
                .is_none()
        );
        let current = || runtime.draft_key(&next.to_string(), "one").unwrap();
        let oversize = ChatDraft {
            text: "x".repeat(crate::chat::MOST_MESSAGE - 1),
            quote: Some("ab".into()),
            literal: false,
        };
        again.put(current(), &oversize, None);
        again.saved().await;
        assert_eq!(Drafts::load(&data).get(&key), Some(&draft));

        let sent = draft.clone();
        draft.text.push_str("edited later");
        again.put(current(), &draft, None);
        again.put(current(), &ChatDraft::default(), Some(&sent));
        assert_eq!(again.get(&key), Some(&draft));
        again.put(key, &ChatDraft::default(), Some(&draft));
        again.saved().await;
        assert!(Drafts::load(&data).entries.is_empty());
    }

    #[tokio::test]
    async fn unsent_text_finds_its_conversation_after_restarts_that_this_device_missed() {
        let (mut runtime, _root) = registry_fixture();
        let [old, now] = [Uuid::now_v7(), Uuid::now_v7()];
        let draft = ChatDraft {
            text: "keep this".into(),
            literal: false,
            quote: None,
        };
        list(&mut runtime, old, None);
        let key = runtime.draft_key(&old.to_string(), "one").unwrap();
        runtime.drafts.put(key, &draft, None);
        list(&mut runtime, now, Some(Uuid::now_v7()));
        let unsent = |runtime: &mut Runtime, host: &str, conversation: &str| {
            let remote = runtime.remotes.get_mut(&now).unwrap();
            remote.listed.host_device_id = host.into();
            runtime.unsent_in(&now.to_string(), conversation)
        };
        assert_eq!(
            unsent(&mut runtime, "studio", "one"),
            None,
            "its session is there"
        );
        runtime.remotes.remove(&old);
        assert_eq!(unsent(&mut runtime, "elsewhere", "one"), None);
        assert_eq!(unsent(&mut runtime, "studio", "two"), None);
        assert_eq!(unsent(&mut runtime, "studio", "one"), Some(draft));
    }
}
