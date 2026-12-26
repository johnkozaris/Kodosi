use std::collections::BTreeSet;

use uuid::Uuid;

use super::{Hidden, Item, PAGE_LIMIT, Payload, ProjectCache};
use crate::{
    dosi::{DosiEntry, DosiFile, DosiLog, DosiRecord, PerFile, SharedText},
    limits::{DOSI_MESSAGE_BYTES, PROJECT_ITEM_BYTES},
    network::{Error, Result, backend_client::BackendClient, http::Credentials},
};

#[cfg(feature = "host")]
use crate::dosi::{WorkspaceResult, WorkspaceWrite};

pub(super) const RECORDS: &str = "network/dosi-records.json";

impl DosiFile {
    const fn item(self, project: Uuid) -> Uuid {
        match self {
            Self::Instructions => project,
            Self::Memory => Uuid::from_u128(project.as_u128() ^ 1),
        }
    }

    #[cfg(feature = "host")]
    const fn payload(self, text: Option<String>) -> Payload {
        match self {
            Self::Instructions => Payload::DosiInstructions { text },
            Self::Memory => Payload::DosiMemory { text },
        }
    }

    fn read(payload: Payload) -> Option<(Self, Option<String>)> {
        match payload {
            Payload::DosiInstructions { text } => Some((Self::Instructions, text)),
            Payload::DosiMemory { text } => Some((Self::Memory, text)),
            _ => None,
        }
    }
}

/// The device that wrote each file.
type Writers = PerFile<Option<String>>;

impl ProjectCache {
    fn dosi_devices(&self, project: Uuid) -> BTreeSet<String> {
        self.projects
            .get(&project)
            .and_then(|cached| cached.newest().ok()?.identities.get(&self.user))
            .map_or_default(|identity| {
                identity
                    .devices
                    .keys()
                    .filter(|device| !crate::identity::recovery::is_recovery_device(device))
                    .cloned()
                    .collect()
            })
    }

    #[cfg(feature = "host")]
    pub(super) fn check_dosi_write(
        &self,
        project: Uuid,
        known: &Item,
        write: &WorkspaceWrite,
    ) -> Result<Option<WorkspaceResult>> {
        let cached = self.projects.get(&project).ok_or(Error::Stale)?;
        if !self.dosi_devices(project).contains(&known.device_id) {
            // A recovered account can verify an old version without having its history key.
            cached.verify(project, known, PROJECT_ITEM_BYTES)?;
            return Ok(None);
        }
        let content = cached.payload(project, known, PROJECT_ITEM_BYTES)?;
        let (_, text) = DosiFile::read(content)
            .filter(|(file, _)| *file == write.edit.file)
            .ok_or(Error::Stale)?;
        Ok(write.check(text.as_deref(), known.sequence))
    }

    fn dosi_records(
        &self,
        project: Uuid,
        items: &[Item],
        log: &mut DosiLog,
        writers: &mut Writers,
    ) -> Result<()> {
        let cached = self.alone(project, Hidden::Dosi)?;
        for item in items {
            if item.user_id != self.user {
                continue;
            }
            let limit = if item.kind == "message" {
                DOSI_MESSAGE_BYTES
            } else {
                PROJECT_ITEM_BYTES
            };
            match cached.synced_payload(project, item, limit)? {
                Some(Payload::Dosi { record }) if item.kind == "message" => {
                    log.entries.push(DosiEntry {
                        sequence: item.sequence,
                        mine: item.device_id == self.device,
                        device: item.device_id.clone(),
                        record,
                    });
                }
                Some(payload) if item.kind == "task" => {
                    if let Some((file, text)) = DosiFile::read(payload)
                        && item.id == file.item(project)
                    {
                        log.files[file] = Some(SharedText { text });
                        writers[file] = Some(item.device_id.clone());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl BackendClient {
    pub(crate) async fn dosi_write(&self, account: Uuid, record: DosiRecord) -> Result<u64> {
        let credentials = self.enrolled_credentials(account)?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let id = Uuid::now_v7();
        let mut payload = Payload::Dosi { record };
        let mut written = self
            .project_write(&credentials, project, id, 0, &payload)
            .await;
        if let Err(error) = &written
            && error.dosi_quota()
            && let Payload::Dosi { record } = &mut payload
            && record.shorten_reply()
        {
            written = self
                .project_write(&credentials, project, id, 0, &payload)
                .await;
        }
        self.hidden_kept(&credentials, Hidden::Dosi, project, written)
            .await
    }

    #[cfg(feature = "host")]
    pub(crate) async fn dosi_save(
        &self,
        account: Uuid,
        write: &WorkspaceWrite,
    ) -> Result<WorkspaceResult> {
        let credentials = self.enrolled_credentials(account)?;
        let project = self.own_hidden(&credentials, Hidden::Dosi).await?;
        let item = write.edit.file.item(project);
        let payload = write.edit.file.payload(write.edit.text.clone());
        let saved = async {
            for _ in 0..3 {
                let files = self.dosi_files(&credentials, project).await?;
                let version = if let Some(known) = files.iter().find(|known| known.id == item) {
                    let cache = credentials.projects().await?;
                    if let Some(result) = cache.check_dosi_write(project, known, write)? {
                        return Ok(result);
                    }
                    known.version
                } else {
                    0
                };
                match self
                    .project_write(&credentials, project, item, version, &payload)
                    .await
                {
                    Err(Error::Backend { status: 409, .. }) => {}
                    written => return written.map(WorkspaceResult::Confirmed),
                }
            }
            Err(Error::Busy)
        }
        .await;
        self.hidden_kept(&credentials, Hidden::Dosi, project, saved)
            .await
    }

    /// Dosi's two files as the server has them now.
    #[cfg(feature = "host")]
    async fn dosi_files(&self, credentials: &Credentials, project: Uuid) -> Result<Vec<Item>> {
        let files = format!("kind=task&limit={PAGE_LIMIT}&after=0");
        Ok(self.read_page(credentials, project, &files).await?.items)
    }

    pub(crate) async fn dosi_read(&self, account: Uuid, after: u64) -> Result<DosiLog> {
        let credentials = self.enrolled_credentials(account)?;
        match self.dosi_read_once(&credentials, after).await {
            // A reset can retire the pinned conversation. Retry only the read.
            Err(Error::Backend { status: 404, .. }) => {
                self.dosi_read_once(&credentials, after).await
            }
            result => result,
        }
    }

    async fn dosi_read_once(&self, credentials: &Credentials, after: u64) -> Result<DosiLog> {
        let project = self.own_hidden(credentials, Hidden::Dosi).await?;
        if after > 0
            && self
                .project_kept(RECORDS, credentials)?
                .is_some_and(|records| records != project)
        {
            return Ok(DosiLog {
                reset: true,
                ..DosiLog::default()
            });
        }
        let read = self.read_dosi(credentials, project, after).await;
        let log = self
            .hidden_kept(credentials, Hidden::Dosi, project, read)
            .await?;
        self.keep_project(RECORDS, credentials, Some(project))?;
        #[cfg(feature = "host")]
        {
            credentials.projects().await?.dosi_files = Some(project);
        }
        Ok(log)
    }

    async fn read_dosi(
        &self,
        credentials: &Credentials,
        project: Uuid,
        after: u64,
    ) -> Result<DosiLog> {
        credentials.projects().await?.writing_key(project)?;
        let mut log = DosiLog::default();
        let mut writers = Writers::default();
        // The log does not bring a file again that this computer had and lost.
        #[cfg(feature = "host")]
        if after > 0 && credentials.projects().await?.dosi_files != Some(project) {
            let files = self.dosi_files(credentials, project).await?;
            let cache = credentials.projects().await?;
            cache.dosi_records(project, &files, &mut log, &mut writers)?;
        }
        let mut after = after;
        loop {
            let page = self
                .read_page(
                    credentials,
                    project,
                    &format!("limit={PAGE_LIMIT}&after={after}"),
                )
                .await?;
            if page.sequence < after {
                log.reset = true;
                return Ok(log);
            }
            let cache = credentials.projects().await?;
            cache.dosi_records(project, &page.items, &mut log, &mut writers)?;
            if !page.has_more {
                log.devices = cache.dosi_devices(project);
                for file in DosiFile::ALL {
                    if writers[file]
                        .as_ref()
                        .is_some_and(|device| !log.devices.contains(device))
                    {
                        log.files[file] = None;
                    }
                }
                log.sequence = page.read_through(after)?;
                return Ok(log);
            }
            drop(cache);
            after = page.read_through(after)?;
        }
    }
}
