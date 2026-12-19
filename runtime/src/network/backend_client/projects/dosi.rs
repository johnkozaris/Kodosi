use std::collections::BTreeSet;

use super::{
    BackendClient, Credentials, Error, Hidden, Item, PAGE_LIMIT, Payload, ProjectCache, Result,
    Uuid,
};
use crate::dosi::{DosiEntry, DosiLog, DosiRecord, SharedText};
#[cfg(feature = "host")]
use crate::dosi::{WorkspaceEdit, WorkspaceResult, WorkspaceWrite};

pub(super) const RECORDS: &str = "network/dosi-records.json";

const fn memory_item(project: Uuid) -> Uuid {
    Uuid::from_u128(project.as_u128() ^ 1)
}

#[derive(Default)]
struct Kept {
    instructions: Option<String>,
    memory: Option<String>,
}

impl ProjectCache {
    fn dosi_devices(&self, credentials: &Credentials, project: Uuid) -> BTreeSet<String> {
        self.projects
            .get(&project)
            .and_then(|cached| cached.states.last_key_value())
            .and_then(|(_, state)| state.identities.get(&credentials.user_id))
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
        credentials: &Credentials,
        project: Uuid,
        known: &Item,
        write: &WorkspaceWrite,
    ) -> Result<Option<WorkspaceResult>> {
        let cached = self.projects.get(&project).ok_or(Error::Stale)?;
        if !self
            .dosi_devices(credentials, project)
            .contains(&known.device_id)
        {
            // A recovered account can verify an old version without having its history key.
            BackendClient::verify_project_content(
                cached,
                project,
                known,
                crate::protocol::PROJECT_ITEM_BYTES,
            )?;
            return Ok(None);
        }
        let content = BackendClient::project_payload(cached, project, known)?;
        let text = match (&write.edit, content) {
            (WorkspaceEdit::Instructions(_), Payload::DosiInstructions { text })
            | (WorkspaceEdit::Memory(_), Payload::DosiMemory { text }) => text,
            _ => return Err(Error::Stale),
        };
        Ok(write.check(text.as_deref(), known.sequence))
    }

    fn dosi_records(
        &self,
        credentials: &Credentials,
        project: Uuid,
        items: &[Item],
        log: &mut DosiLog,
        kept: &mut Kept,
    ) -> Result<()> {
        self.alone(credentials, project, Hidden::Dosi)?;
        let cached = self
            .projects
            .get(&project)
            .ok_or_else(|| Error::Text(text!("Project keys are missing.")))?;
        for item in items {
            if item.user_id != credentials.user_id {
                continue;
            }
            let limit = if item.kind == "message" {
                crate::protocol::DOSI_MESSAGE_BYTES
            } else {
                crate::protocol::PROJECT_ITEM_BYTES
            };
            match BackendClient::read_project_payload(cached, project, item, limit) {
                Ok(Payload::Dosi { record }) if item.kind == "message" => {
                    log.entries.push(DosiEntry {
                        sequence: item.sequence,
                        mine: item.device_id == credentials.keys.device_id,
                        device: item.device_id.clone(),
                        record,
                    });
                }
                Ok(Payload::DosiInstructions { text })
                    if item.kind == "task" && item.id == project =>
                {
                    log.instructions = Some(SharedText { text });
                    kept.instructions = Some(item.device_id.clone());
                }
                Ok(Payload::DosiMemory { text })
                    if item.kind == "task" && item.id == memory_item(project) =>
                {
                    log.memory = Some(SharedText { text });
                    kept.memory = Some(item.device_id.clone());
                }
                Ok(_) => {}
                Err(error) => tracing::debug!(%error, "Dosi passed over a record it cannot read"),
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
            .project_write(&credentials, project, id, "message", 0, &payload)
            .await;
        if let Err(error) = &written
            && error.dosi_quota()
            && let Payload::Dosi { record } = &mut payload
            && record.shorten_reply()
        {
            written = self
                .project_write(&credentials, project, id, "message", 0, &payload)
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
        let (item, payload) = match &write.edit {
            WorkspaceEdit::Instructions(text) => {
                (project, Payload::DosiInstructions { text: text.clone() })
            }
            WorkspaceEdit::Memory(text) => (
                memory_item(project),
                Payload::DosiMemory { text: text.clone() },
            ),
        };
        let saved = async {
            for _ in 0..3 {
                let page = self
                    .read_page(
                        &credentials,
                        project,
                        &format!("kind=task&limit={PAGE_LIMIT}&after=0"),
                    )
                    .await?;
                let version = if let Some(known) = page.items.iter().find(|known| known.id == item)
                {
                    let cache = self.inner.projects.lock().await;
                    if let Some(result) =
                        cache.check_dosi_write(&credentials, project, known, write)?
                    {
                        return Ok(result);
                    }
                    known.version
                } else {
                    0
                };
                match self
                    .project_write(&credentials, project, item, "task", version, &payload)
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
        Ok(log)
    }

    async fn read_dosi(
        &self,
        credentials: &Credentials,
        project: Uuid,
        after: u64,
    ) -> Result<DosiLog> {
        self.inner
            .projects
            .lock()
            .await
            .writing_key(credentials, project)?;
        let mut log = DosiLog::default();
        let mut kept = Kept::default();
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
            let cache = self.inner.projects.lock().await;
            cache.dosi_records(credentials, project, &page.items, &mut log, &mut kept)?;
            if !page.has_more {
                log.devices = cache.dosi_devices(credentials, project);
                if kept
                    .instructions
                    .is_some_and(|device| !log.devices.contains(&device))
                {
                    log.instructions = None;
                }
                if kept
                    .memory
                    .is_some_and(|device| !log.devices.contains(&device))
                {
                    log.memory = None;
                }
                log.sequence = page.read_through(after)?;
                return Ok(log);
            }
            drop(cache);
            after = page.read_through(after)?;
        }
    }
}
