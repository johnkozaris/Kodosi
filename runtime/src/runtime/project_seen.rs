use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::Path,
};

use uuid::Uuid;

use super::{Runtime, saver::Saver, unread::UnreadMarks};
use crate::{Error, EventBody, Result, projects::Snapshot, protocol::ProjectEntry};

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
        let Some(EventBody::ProjectsSnapshot { projects, .. }) =
            self.lists.get("projects.snapshot")
        else {
            return None;
        };
        let project = projects.iter().find(|project| project.id == id)?;
        Some(project.name.clone())
    }

    pub(super) fn take_back_projects(&mut self, now: tokio::time::Instant) {
        for id in self.projects.unread.look(&self.projects.looked, now) {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.take_back_mark(crate::network::Marked::Project(id));
            }
        }
    }

    pub(super) fn mark_unread(&self, projects: &mut [ProjectEntry]) {
        let state = &self.projects;
        let seen = state.seen.of(self.scope.user.as_deref());
        for project in projects {
            let position = seen.and_then(|seen| seen.get(&project.id)).copied();
            let latest = state.latest.get(&project.id).copied();
            project.unread = state.unread.contains(&project.id)
                || latest.is_some_and(|latest| latest > position.unwrap_or_default());
        }
    }

    pub(super) fn take_project_marks(
        &mut self,
        projects: &[ProjectEntry],
        truncated: bool,
        mut marked: BTreeSet<String>,
    ) {
        let present = projects.iter().map(|project| project.id.clone()).collect();
        if truncated {
            self.projects.unread.keep_unlisted(&present, &mut marked);
        } else {
            self.projects.latest.retain(|id, _| present.contains(id));
            self.projects_listed(&present);
        }
        self.projects.unread.listed(marked, &BTreeSet::new());
        let marks = &self.projects.unread;
        self.projects.looked.retain(|id| marks.contains(id));
    }

    pub(super) fn publish_projects(&mut self) {
        let Some(mut list) = self.lists.remove("projects.snapshot") else {
            return;
        };
        if let EventBody::ProjectsSnapshot { projects, .. } = &mut list {
            self.mark_unread(projects);
        }
        self.keep_list(list.clone());
        self.emit(list);
    }

    pub(super) fn content_changed(&mut self, content: &Snapshot) {
        let id = &content.project_id;
        let user = self.scope.user.as_deref();
        let known = self.projects.latest.get(id).copied().unwrap_or_default();
        let latest = content
            .messages
            .iter()
            .filter(|message| {
                !message.deleted
                    && (message.agent.is_some() || user != Some(message.author_id.as_str()))
            })
            .map(|message| message.position)
            .max()
            .filter(|latest| *latest > known);
        if let Some(latest) = latest {
            self.projects.latest.insert(id.clone(), latest);
        }
        let cleared = content.cleared_position;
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
