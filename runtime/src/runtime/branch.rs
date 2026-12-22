use std::{
    io::Read as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use tokio::{sync::Mutex, time::Instant};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, completion::Completion, local::canvas_folder};
use crate::worktree::{Worktree, WorktreeChanges};
use crate::{Error, Result};

const COUNT_EVERY: Duration = Duration::from_secs(10);
const MAX_COUNTS: usize = 4;

pub(super) struct Branch {
    pub tree: Worktree,
    next: Option<Instant>,
    file: Arc<Mutex<PathBuf>>,
    closed: CancellationToken,
}

impl Branch {
    pub(super) fn new(tree: Worktree, files: &Path) -> Self {
        let name = tree.path.file_name().unwrap_or_default().to_string_lossy();
        let file = canvas_folder(files).join(format!("{name}.diff"));
        Self {
            tree,
            next: Some(Instant::now()),
            file: Arc::new(Mutex::new(file)),
            closed: CancellationToken::new(),
        }
    }

    pub(super) fn finish(&self, remove: bool) -> impl Future<Output = ()> + use<> {
        self.closed.cancel();
        let file = self.file.clone();
        let tree = remove.then(|| self.tree.clone());
        async move {
            // A private file write already in progress must finish before the folder goes.
            drop(file.lock().await);
            if let Some(tree) = tree {
                crate::worktree::remove_unchanged(tree).await;
            }
        }
    }

    fn refresh(
        &self,
        canvas: crate::canvas::CanvasHandle,
        show: Option<String>,
    ) -> impl Future<Output = Result<Option<WorktreeChanges>>> + Send + use<> {
        let file = self.file.clone();
        let tree = self.tree.clone();
        let closed = self.closed.clone();
        let refresh = async move {
            // Serialize opens and background updates. A closed tab stays closed.
            let guard = file.lock_owned().await;
            let path = guard.clone();
            let preview = show.is_some() || canvas.shows(&path);
            let (counts, diff) = tree.inspect(preview).await?;
            if !preview || (show.is_none() && !canvas.shows(&path)) {
                return Ok(counts);
            }
            let written = tokio::task::spawn_blocking(move || write_diff(&guard, &diff))
                .await
                .map_err(std::io::Error::from)?;
            if let Some(session) = show {
                written?;
                canvas
                    .show(crate::canvas::Show {
                        paths: vec![path],
                        address: None,
                        browser_as_it_is: false,
                        screen: None,
                        folder: tree.path,
                        session,
                        agent: None,
                    })
                    .await
                    .map_err(Error::Text)?;
            } else if let Err(error) = written {
                tracing::debug!(%error, "the diff on the canvas stays as it was");
            }
            Ok(counts)
        };
        async move {
            closed
                .run_until_cancelled(refresh)
                .await
                .unwrap_or(Err(Error::NotFound))
        }
    }
}

fn write_diff(file: &Path, diff: &str) -> Result<()> {
    let parent = file.parent().ok_or(Error::NotFound)?;
    kodosi_os::fs::create_private_dir(parent)?;
    if let Some(name) = file.file_name().and_then(|value| value.to_str())
        && let Ok(previous) = kodosi_os::fs::open_dir(parent)
            .and_then(|dir| kodosi_os::fs::open_file_beneath(&dir, name))
    {
        let mut bytes = Vec::new();
        if previous
            .take(diff.len() as u64 + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes == diff.as_bytes()
        {
            return Ok(());
        }
    }
    kodosi_os::fs::write_private(file, diff.as_bytes())?;
    Ok(())
}

impl Runtime {
    pub(super) fn unused_branch(&self, id: Uuid, local: &super::local::Local) -> bool {
        let Some(branch) = &local.branch else {
            return false;
        };
        let inside = |directory: &Option<String>| {
            directory
                .as_deref()
                .is_some_and(|dir| Path::new(dir).starts_with(&branch.tree.path))
        };
        !self.creating.values().any(|command| {
            matches!(command, crate::Command::CreateSession { working_dir, .. } if inside(working_dir))
        }) && !self.local.iter().any(|(other, local)| *other != id && inside(&local.entry.working_dir))
    }

    pub(super) fn count_branch(&mut self, id: Uuid) {
        if let Some(local) = self.local.get_mut(&id)
            && let Some(branch) = &mut local.branch
            && let Some(next) = &mut branch.next
        {
            *next = Instant::now();
            self.count_branches();
        }
    }

    pub(super) fn count_branches(&mut self) {
        let now = Instant::now();
        let mut available = MAX_COUNTS;
        let mut due = Vec::new();
        for (&id, local) in &self.local {
            let Some(branch) = &local.branch else {
                continue;
            };
            match branch.next {
                None => available = available.saturating_sub(1),
                Some(at) if at <= now => due.push((at, id)),
                Some(_) => {}
            }
        }
        due.sort_unstable();
        available = available.min(super::MAX_JOBS.saturating_sub(self.jobs.len()));
        for (_, id) in due.into_iter().take(available) {
            let Some(local) = self.local.get_mut(&id) else {
                continue;
            };
            let Some(branch) = &mut local.branch else {
                continue;
            };
            branch.next = None;
            let refresh = branch.refresh(local.terminal.canvas.clone(), None);
            self.spawn(async move {
                Completion::Counted {
                    id,
                    changes: refresh.await,
                }
            });
        }
    }

    pub(super) fn counted(&mut self, id: Uuid, changes: Result<Option<WorktreeChanges>>) {
        let Some(local) = self.local.get_mut(&id) else {
            return;
        };
        let Some(branch) = &mut local.branch else {
            return;
        };
        branch.next = Some(Instant::now() + COUNT_EVERY);
        let changes = match changes {
            Ok(changes) => changes,
            Err(error) => {
                tracing::debug!(%error, "a branch folder was not counted");
                return;
            }
        };
        if local.entry.changes == changes {
            return;
        }
        local.entry.changes = changes;
        if local.terminal.set_changes(changes).is_err() {
            tracing::debug!("a terminal closed before it heard its changes");
        }
        self.publish_catalog();
    }

    pub(super) fn changes_shown(
        &self,
        id: Uuid,
    ) -> Result<impl Future<Output = Result<()>> + Send + use<>> {
        let local = self.local.get(&id).ok_or(Error::NotFound)?;
        let branch = local
            .branch
            .as_ref()
            .ok_or_else(|| Error::Refused(text!("This session has no branch of its own.")))?;
        let refresh = branch.refresh(
            local.terminal.canvas.clone(),
            Some(local.entry.name.clone()),
        );
        Ok(async move { refresh.await.map(drop) })
    }

    pub(super) fn show_changes_here(&mut self, id: Uuid) {
        if self.job_capacity().is_err() {
            return;
        }
        match self.changes_shown(id) {
            Ok(shown) => self.spawn(async move {
                Completion::ChangesShown {
                    result: shown.await,
                }
            }),
            Err(error) => tracing::debug!(%error, "the diff of a terminal was not shown"),
        }
    }
}
