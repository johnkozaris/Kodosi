use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use serde_json::{Value, json};
use uuid::Uuid;

use super::{Runtime, saver::Saver, unread::UnreadMarks};
use crate::{Error, Result};

pub(super) struct ProjectSeen {
    accounts: BTreeMap<String, BTreeMap<String, u64>>,
    saver: Saver,
}

impl ProjectSeen {
    pub(super) fn load(data_root: &Path) -> Self {
        let (accounts, saver) = Saver::load(
            data_root.join("network").join("room-seen.json"),
            "which project messages were seen",
        );
        Self { accounts, saver }
    }

    pub(super) fn of(&self, user: Option<&str>) -> Option<&BTreeMap<String, u64>> {
        self.accounts.get(user?)
    }

    pub(super) fn raise(
        &mut self,
        user: &str,
        project: &str,
        position: u64,
        initial_history: Option<u64>,
    ) -> bool {
        let seen = self.accounts.entry(user.to_owned()).or_default();
        let previous = seen.get(project).copied();
        let mark = previous
            .or(initial_history)
            .unwrap_or_default()
            .max(position);
        if previous == Some(mark) {
            return false;
        }
        seen.insert(project.to_owned(), mark);
        self.saver.save_json(&self.accounts);
        true
    }

    pub(super) async fn saved(&self) {
        self.saver.saved().await;
    }
}

/// What this account has seen of its projects, and what is new in them.
pub(super) struct Projects {
    pub(super) latest: HashMap<String, u64>,
    pub(super) seen: ProjectSeen,
    pub(super) unread: UnreadMarks,
    pub(super) looked: BTreeSet<String>,
}

impl Projects {
    pub(super) fn load(data_root: &Path) -> Self {
        Self {
            latest: HashMap::new(),
            seen: ProjectSeen::load(data_root),
            unread: UnreadMarks::default(),
            looked: BTreeSet::new(),
        }
    }

    pub(super) fn forget_account(&mut self) {
        self.latest.clear();
        self.unread = UnreadMarks::default();
        self.looked.clear();
    }

    pub(super) fn due(&self) -> Option<tokio::time::Instant> {
        self.unread.due(&self.looked)
    }
}

impl Runtime {
    pub(super) fn project_name(&self, id: &str) -> Option<String> {
        self.cached_events
            .get("projects.snapshot")?
            .get("projects")?
            .as_array()?
            .iter()
            .find(|project| project["id"] == id)?
            .get("name")?
            .as_str()
            .map(str::to_owned)
    }

    pub(super) fn take_back_projects(&mut self, now: tokio::time::Instant) {
        for id in self.projects.unread.look(&self.projects.looked, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(crate::network::Marked::Project(id));
            }
        }
    }

    pub(super) fn with_unread(&self, mut snapshot: Value) -> Value {
        let seen = self.projects.seen.of(self.scope.user.as_deref());
        for project in snapshot
            .get_mut("projects")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            let id = project["id"].as_str().unwrap_or_default();
            let position = seen
                .and_then(|seen| seen.get(id))
                .copied()
                .unwrap_or_default();
            let unread = self.projects.unread.contains(id)
                || self
                    .projects
                    .latest
                    .get(id)
                    .is_some_and(|latest| *latest > position);
            project["unread"] = json!(unread);
        }
        snapshot
    }

    pub(super) fn take_project_marks(&mut self, mut snapshot: Value) -> Value {
        let mut marked = BTreeSet::new();
        let mut present = BTreeSet::new();
        for project in snapshot
            .get_mut("projects")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            let unread = project.remove("markedUnread") == Some(json!(true));
            if let Some(id) = project.get("id").and_then(Value::as_str) {
                present.insert(id.to_owned());
                if unread {
                    marked.insert(id.to_owned());
                }
            }
        }
        if snapshot["projectsTruncated"] == true {
            self.projects.unread.keep_unlisted(&present, &mut marked);
        } else {
            self.projects.latest.retain(|id, _| present.contains(id));
            #[cfg(feature = "host")]
            self.mentions.retain_projects(&present);
        }
        self.projects.unread.listed(marked, &BTreeSet::new());
        let marks = &self.projects.unread;
        self.projects.looked.retain(|id| marks.contains(id));
        snapshot
    }

    pub(super) fn publish_projects(&mut self) {
        if let Some((kind, snapshot)) = self.cached_events.remove_entry("projects.snapshot") {
            let snapshot = self.with_unread(snapshot);
            self.cached_events.insert(kind, snapshot.clone());
            self.emit(snapshot);
        }
    }

    pub(super) fn content_changed(&mut self, content: &Value) {
        let Some(id) = content["projectId"].as_str() else {
            return;
        };
        let user = self.scope.user.as_deref();
        let known = self.projects.latest.get(id).copied().unwrap_or_default();
        let latest = content["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|message| {
                message["deleted"] != true
                    && (message["agent"].is_string() || message["authorId"].as_str() != user)
            })
            .filter_map(|message| message["position"].as_u64())
            .max()
            .filter(|latest| *latest > known);
        if let Some(latest) = latest {
            self.projects.latest.insert(id.to_owned(), latest);
        }
        let cleared = content["clearedPosition"].as_u64().unwrap_or_default();
        let marked = user.is_some_and(|user| self.projects.seen.raise(user, id, cleared, latest));
        if latest.is_some() || (marked && cleared > 0) {
            self.publish_projects();
        }
    }

    pub(super) fn see_project(
        &mut self,
        project: &str,
        position: u64,
        looking: bool,
    ) -> Result<()> {
        self.raise_seen(project, position)?;
        if looking && self.projects.unread.contains(project) {
            self.projects.looked.insert(project.to_owned());
            self.take_back_projects(tokio::time::Instant::now());
        }
        Ok(())
    }

    pub(super) fn raise_seen(&mut self, project: &str, position: u64) -> Result<()> {
        let user = self
            .scope
            .user
            .as_deref()
            .ok_or_else(|| Error::Refused(text!("Sign in to use projects.")))?;
        if self.projects.seen.raise(user, project, position, None) {
            self.publish_projects();
        }
        Ok(())
    }
}
