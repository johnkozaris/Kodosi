//! Keeps an open notebook and its project on the server the same.

use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use notes::{Notes, Push};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use tokio_util::sync::{CancellationToken, DropGuard};
use uuid::Uuid;

use super::desk::Desk;
use crate::{
    diagnostics::Repeats,
    network::{self, BackendClient, Backoff, NoteWrite, NotesPage},
};

/// Where a device keeps how far it has read the notes of a person on the server.
pub(super) fn heard_file(root: &Path, name: &str) -> PathBuf {
    root.join(format!("{name}.heard.json"))
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Heard {
    project: Uuid,
    sequence: u64,
    units: usize,
}

impl Heard {
    fn kept(file: &Path, notes: &Notes) -> Option<Self> {
        let heard: Self = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        let sequence = if heard.units > traded(notes) {
            0
        } else {
            heard.sequence
        };
        Some(Self { sequence, ..heard })
    }
}

fn traded(notes: &Notes) -> usize {
    notes.versions().filter(|(_, version)| *version > 0).count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Read,
    Write,
}

pub(super) struct Trade {
    network: BackendClient,
    account: Uuid,
    desk: Arc<Desk>,
    heard_file: PathBuf,
    heard: Option<Heard>,
}

impl Trade {
    pub(super) fn new(
        network: &BackendClient,
        desk: &Arc<Desk>,
        root: &Path,
        account: Uuid,
    ) -> Self {
        Self {
            network: network.clone(),
            account,
            heard_file: heard_file(root, &account.to_string()),
            heard: None,
            desk: Arc::clone(desk),
        }
    }

    pub(super) fn start(self) -> DropGuard {
        let closed = CancellationToken::new();
        let ended = closed.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = ended.cancelled() => {}
                () = self.run() => {}
            }
        });
        closed.drop_guard()
    }

    pub(super) async fn run(mut self) {
        let desk = Arc::clone(&self.desk);
        let _alone = desk.syncing.lock().await;
        let file = self.heard_file.clone();
        let Ok(heard) = self
            .desk
            .work(move |notes| {
                notes.dropped(true)?;
                Ok(Heard::kept(&file, notes))
            })
            .await
        else {
            return;
        };
        self.heard = heard;
        let link = Arc::clone(self.network.link());
        let mut backoff = Backoff::new();
        let mut failure = Repeats::new();
        let mut read = true;
        let mut unsent = true;
        let mut retry_at: Option<Instant> = None;
        loop {
            if link.in_background() {
                link.until_background(false).await;
                retry_at = None;
            }
            let asked = self.desk.asked();
            unsent |= asked.edits.is_some();
            if asked.noticed {
                unsent = true;
                retry_at = None;
                read |= asked.read || self.heard.is_none_or(|heard| asked.newest > heard.sequence);
            }
            let now = Instant::now();
            let quiet_until = asked.edits.map_or(now, |edits| edits.due);
            let step = if retry_at.is_some_and(|at| at > now) {
                None
            } else if read {
                Some(Step::Read)
            } else if unsent && quiet_until <= now {
                Some(Step::Write)
            } else {
                None
            };
            let Some(step) = step else {
                let due = if read {
                    retry_at
                } else if unsent {
                    Some(retry_at.map_or(quiet_until, |at| at.max(quiet_until)))
                } else {
                    None
                };
                tokio::select! {
                    () = self.desk.news.notified() => {}
                    () = link.until_background(true) => {}
                    () = tokio::time::sleep_until(due.unwrap_or(now)), if due.is_some() => {}
                }
                continue;
            };
            let done = match step {
                Step::Read => self.read().await,
                Step::Write => self.write().await,
            };
            match done {
                Ok(()) => {
                    (read, unsent) = (false, step == Step::Read);
                    backoff.worked();
                    failure.worked();
                    retry_at = None;
                }
                Err(error) => {
                    if matches!(error, network::Error::UpdateRequired) {
                        self.network.update_required();
                    }
                    if failure.new_failure(&error) {
                        tracing::warn!(%error, "the notes wait for the server");
                    }
                    retry_at = Some(Instant::now() + backoff.wait());
                }
            }
        }
    }

    async fn read(&mut self) -> network::Result<()> {
        loop {
            let heard = self.heard;
            let page = self
                .network
                .notes_read(
                    self.account,
                    heard.map(|heard| (heard.project, heard.sequence)),
                )
                .await?;
            let start_over = page.lost || heard.is_none_or(|heard| heard.project != page.project);
            let (project, sequence, more) = (page.project, page.sequence, page.more);
            self.take(page, start_over).await?;
            self.hear(project, sequence).await?;
            if !more {
                return Ok(());
            }
        }
    }

    async fn take(&self, page: NotesPage, start_over: bool) -> io::Result<()> {
        if start_over {
            self.desk.work(Notes::start_over).await?;
        }
        for unit in page.units {
            self.desk
                .tell(move |notes| notes.fetched(&unit.unit, unit.version, &unit.bytes))
                .await?;
        }
        Ok(())
    }

    async fn full(&self, full: bool) -> io::Result<()> {
        self.desk.tell(move |notes| Ok(notes.full(full))).await
    }

    async fn write(&mut self) -> network::Result<()> {
        loop {
            let Some(heard) = self.heard else {
                return Ok(());
            };
            let desk = Arc::clone(&self.desk);
            let offered = Instant::now();
            let next = self
                .desk
                .work(move |notes| {
                    if desk.writing_at(offered) {
                        Ok(None)
                    } else {
                        notes.push().map(Some)
                    }
                })
                .await?;
            let Some(next) = next else {
                return Ok(());
            };
            let Some(push) = next else {
                self.full(false).await?;
                return Ok(());
            };
            let written = self
                .network
                .notes_write(
                    self.account,
                    heard.project,
                    &push.unit,
                    push.expected,
                    &push.bytes,
                )
                .await;
            match written {
                Ok(NoteWrite::Taken(sequence)) => {
                    let version = push.expected + 1;
                    self.desk.work(move |notes| notes.pushed(version)).await?;
                    if sequence == heard.sequence + 1 {
                        self.hear(heard.project, sequence).await?;
                    }
                }
                Ok(NoteWrite::Changed) => {
                    let moved_on = self.read_past(&push).await;
                    self.drop_push(true).await?;
                    if !moved_on? {
                        return Ok(());
                    }
                }
                Ok(NoteWrite::Full) => {
                    self.drop_push(true).await?;
                    self.full(true).await?;
                    return Ok(());
                }
                Ok(NoteWrite::Refused) => self.drop_push(false).await?,
                Ok(NoteWrite::TooLarge) => self.desk.work(Notes::too_large).await?,
                Ok(NoteWrite::Moved) => {
                    self.drop_push(true).await?;
                    self.read().await?;
                }
                Err(error) => {
                    self.drop_push(true).await?;
                    return Err(error);
                }
            }
        }
    }

    async fn drop_push(&self, again: bool) -> io::Result<()> {
        self.desk.work(move |notes| notes.dropped(again)).await
    }

    async fn read_past(&mut self, push: &Push) -> network::Result<bool> {
        self.read().await?;
        if self.moved_on(push).await? {
            return Ok(true);
        }
        self.heard = self.heard.map(|heard| Heard {
            sequence: 0,
            ..heard
        });
        self.read().await?;
        Ok(self.moved_on(push).await?)
    }

    async fn moved_on(&self, push: &Push) -> io::Result<bool> {
        let (unit, expected) = (push.unit.clone(), push.expected);
        self.desk
            .work(move |notes| {
                Ok(notes
                    .versions()
                    .any(|(name, version)| name == unit && version != expected))
            })
            .await
    }

    async fn hear(&mut self, project: Uuid, sequence: u64) -> io::Result<()> {
        let (file, known) = (self.heard_file.clone(), self.heard);
        let heard = self
            .desk
            .work(move |notes| {
                let heard = Heard {
                    project,
                    sequence,
                    units: traded(notes),
                };
                if known != Some(heard) {
                    kodosi_os::fs::write_private(&file, &serde_json::to_vec(&heard)?)?;
                }
                Ok(heard)
            })
            .await?;
        self.heard = Some(heard);
        Ok(())
    }
}
