//! A session that runs on this computer, from its first command to its last file.

use std::{
    collections::{BTreeSet, HashSet},
    path::{Path, PathBuf},
};

use tokio::sync::{broadcast, mpsc, watch};
use uuid::Uuid;

use super::{Runtime, branch, messages, restore};
use crate::{
    Command,
    network::LocalPublication,
    protocol::{SessionEntry, SessionStatus},
    terminal::{TerminalMetadata, TerminalSession},
};

pub(super) struct Local {
    pub(super) terminal: TerminalSession,
    pub(super) entry: SessionEntry,
    pub(super) creation: Command,
    pub(super) published: bool,
    pub(super) project_sequence: u64,
    pub(super) branch: Option<branch::Branch>,
    pub(super) wanted: Option<restore::Sharing>,
    pub(super) conversation: restore::Conversation,
    pub(super) changed: crate::agents::AgentSettings,
    pub(super) runs: Option<crate::terminal::AgentRuns>,
    pub(super) account_folder: Option<PathBuf>,
    pub(super) marked: watch::Sender<Option<crate::terminal::Waiting>>,
    pub(super) files: (Uuid, PathBuf),
}

impl Local {
    pub(super) fn stop(
        &self,
        comes_back: bool,
        remove_branch: bool,
    ) -> impl Future<Output = ()> + use<> {
        let terminal = self.terminal.clone();
        let canvas = terminal.canvas.end(!comes_back);
        let branch = self
            .branch
            .as_ref()
            .map(|branch| branch.finish(remove_branch));
        let files = (!comes_back).then(|| self.files.1.clone());
        async move {
            let stopped = terminal.close().await;
            canvas.await;
            if stopped.is_err() {
                return;
            }
            if let Some(branch) = branch {
                branch.await;
            }
            if let Some(files) = files {
                remove_session_files(files).await;
            }
        }
    }

    pub(super) fn comes_back(&self) -> bool {
        !self.terminal.is_closed() && self.entry.status != SessionStatus::Closing
    }

    pub(super) fn ran(
        &self,
        agent: crate::agents::Agent,
        settings: crate::agents::AgentSettings,
    ) -> crate::agents::AgentSettings {
        match self.runs.as_ref().filter(|runs| runs.agent == agent) {
            Some(runs) => settings.ran(&runs.settings),
            None => settings,
        }
    }

    pub(super) fn take_runs(&mut self) -> bool {
        let Some(agent) = self
            .entry
            .program
            .as_deref()
            .and_then(crate::agents::Agent::named)
        else {
            return false;
        };
        let settings = self.ran(
            agent,
            self.entry.program_settings.clone().unwrap_or_default(),
        );
        if self.entry.program_settings.as_ref() == Some(&settings) {
            return false;
        }
        self.set_settings(settings);
        true
    }

    pub(super) fn set_settings(&mut self, settings: crate::agents::AgentSettings) {
        self.entry.program_live = crate::agents::live_of(
            self.entry.program.as_deref(),
            self.entry.face,
            Some(&settings),
        );
        self.entry.program_settings = Some(settings.clone());
        self.describe(|record| record.settings = Some(Box::new(settings)));
    }

    /// Adds what this computer knows about the program to the record that viewers get, unless
    /// another program runs by now.
    pub(super) fn describe(&self, change: impl FnOnce(&mut TerminalMetadata)) {
        self.terminal.record.send_if_modified(|record| {
            let same = record.program == self.entry.program;
            if same {
                change(record);
            }
            same
        });
    }

    pub(super) fn set_project(
        &mut self,
        id: Uuid,
        project: Option<String>,
        mentions: &mut messages::Mentions,
    ) {
        if self.entry.project_id != project {
            mentions.forget(id);
            self.entry.project_id = project;
            self.entry.project_name = None;
        }
    }

    /// The shared browser uses the owner's own sign-ins only while nobody else sees the session.
    pub(super) fn tell_canvas_who_shares(&self) {
        let shared = !self.entry.shared_with.is_empty() || self.entry.project_id.is_some();
        self.terminal.canvas.set_shared(shared);
    }

    pub(super) fn publication(
        &self,
        id: Uuid,
    ) -> (
        LocalPublication,
        mpsc::Sender<crate::network::HostRequest>,
        broadcast::Receiver<crate::network::PublishedFrame>,
        crate::network::PublishedMark,
    ) {
        (
            LocalPublication {
                session_id: id,
                incarnation_id: self.terminal.incarnation_id,
                name: self.entry.name.clone(),
                project_id: self
                    .entry
                    .project_id
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok()),
                project_sequence: self.project_sequence,
                shared_with: if self.entry.project_id.is_some() {
                    BTreeSet::new()
                } else {
                    self.entry.shared_with.iter().cloned().collect()
                },
                restored_from: self
                    .entry
                    .restored_from
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok()),
                dosi: false,
            },
            self.terminal.host_requests.clone(),
            self.terminal.output(),
            self.marked.subscribe(),
        )
    }
}

pub(super) struct StartedSession {
    pub(super) cleanup: tokio_util::task::TaskTracker,
    pub(super) terminal: Option<TerminalSession>,
    pub(super) opens_chat: bool,
    pub(super) directory: PathBuf,
    pub(super) repository_dir: Option<PathBuf>,
    pub(super) worktree: Option<crate::worktree::Worktree>,
}

impl Drop for StartedSession {
    fn drop(&mut self) {
        let terminal = self.terminal.take();
        let worktree = self.worktree.take();
        if terminal.is_some() || worktree.is_some() {
            self.cleanup.spawn(async move {
                if let Some(terminal) = terminal
                    && terminal.close().await.is_err()
                {
                    return;
                }
                if let Some(worktree) = worktree {
                    crate::worktree::remove_unchanged(worktree).await;
                }
            });
        }
    }
}

pub(super) fn canvas_folder(files: &Path) -> PathBuf {
    files.with_extension("canvas")
}

async fn remove_session_files(files: PathBuf) {
    remove_files(canvas_folder(&files)).await;
    remove_files(files).await;
}

pub(super) async fn keep_files(data_root: &Path, returning: HashSet<Uuid>) {
    let root = crate::terminal::files_root(data_root);
    drop(
        tokio::task::spawn_blocking(move || {
            for folder in std::fs::read_dir(root).into_iter().flatten().flatten() {
                let kept = folder
                    .file_name()
                    .to_str()
                    .and_then(|name| {
                        Uuid::parse_str(name.strip_suffix(".canvas").unwrap_or(name)).ok()
                    })
                    .is_some_and(|id| returning.contains(&id));
                if !kept {
                    drop(std::fs::remove_dir_all(folder.path()));
                }
            }
        })
        .await,
    );
}

pub(super) async fn remove_files(folder: PathBuf) {
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await);
}

impl Runtime {
    pub(super) async fn stop_locals(&self) {
        for (&id, local) in &self.local {
            let returning = local.comes_back();
            self.cleanup
                .spawn(local.stop(returning, !returning && self.unused_branch(id, local)));
        }
        self.cleanup.close();
        self.cleanup.wait().await;
    }

    pub(super) fn ended(&mut self, id: Uuid) {
        self.links.retire(id);
        self.drafts.forget(&id.to_string());
        self.mentions.forget(id);
        self.agent_changes.forget(id);
        self.launcher.release_quiet(id);
        if let Some(local) = self.local.remove(&id) {
            self.cleanup
                .spawn(local.stop(false, self.unused_branch(id, &local)));
            if local.published || self.publications.publishing.contains(&id) {
                self.publications.retiring.insert(id);
            }
        }
        self.publish_catalog();
        self.retire_publications();
    }
}
