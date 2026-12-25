//! The host's view of a session and the access it is willing to grant.
use std::{collections::BTreeSet, sync::Arc, time::Duration};

use reqwest::Method;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    Account, BackendClient, Command, Credentials, Error, Result, SessionDto, host_label, named,
    terminal_connections,
};
use crate::network::{
    HostRequest, LocalPublication, NetworkEvent, PublicationOutput, PublishedStatus,
    SessionSharing,
    terminal_connections::{Publication, Sharing},
};

impl Account {
    pub(super) fn publication(&self, id: Uuid) -> Option<Arc<Publication>> {
        self.state().publications.get(&id).cloned()
    }

    pub(super) fn publications(&self) -> Vec<Arc<Publication>> {
        self.state().publications.values().cloned().collect()
    }

    /// Each shared session looks at its viewers again.
    pub(super) fn review_access(&self) {
        for publication in self.state().publications.values() {
            publication.invalidate();
        }
    }
}

impl BackendClient {
    pub(crate) async fn publish(
        &self,
        mut info: LocalPublication,
        requests: mpsc::Sender<HostRequest>,
        output: PublicationOutput,
        status: PublishedStatus,
    ) -> Result<()> {
        let _operation = self.settled().await?;
        let credentials = self.credentials()?;
        if !credentials.enrolled {
            return Err(Error::EnrollmentRequired);
        }
        if let Some(project) = info.project_id {
            self.refresh_project_keys(&credentials, project, None)
                .await?;
        }
        if let Some(publication) = credentials.account.publication(info.session_id) {
            if publication.sharing.read().await.local.incarnation_id != info.incarnation_id {
                return Err(Error::Stale);
            }
            return Ok(());
        }
        let body = publication_body(&info, &credentials.keys.device_id, info.project_id);
        let mut dto: SessionDto = credentials
            .device()
            .ask(Method::POST, "api/sessions", body)
            .await?;
        if !info.matches(&dto, &credentials) {
            return Err(Error::Stale);
        }
        // A retried create may return a session where someone has already left.
        if dto.authorization_revision > 1 {
            info.shared_with
                .retain(|user| dto.shared_with.contains(user));
        }
        if info.project_id.is_none()
            && dto.project_id.is_none()
            && dto.shared_with.iter().cloned().collect::<BTreeSet<_>>() != info.shared_with
        {
            dto = self
                .put_members(&credentials, &dto, &info.shared_with)
                .await?;
            if !info.matches(&dto, &credentials) {
                return Err(Error::Stale);
            }
        }
        credentials.check()?;
        let id = info.session_id;
        let lifetime = credentials.account.lifetime.child_token();
        let publication = Publication::new(info, requests, status, dto, lifetime);
        let publication = Arc::new(publication);
        {
            let active = &mut credentials.account.state().publications;
            if active.contains_key(&id) {
                return Err(Error::Busy);
            }
            active.insert(id, Arc::clone(&publication));
        }
        terminal_connections::spawn_host(self.clone(), publication, output);
        Ok(())
    }

    pub(crate) async fn unpublish(&self, id: Uuid) -> Result<()> {
        let account = self.account();
        let Some(publication) = account.publication(id) else {
            return Ok(());
        };
        let _drained =
            tokio::time::timeout(Duration::from_secs(12), publication.drained.cancelled()).await;
        let _operation = self.inner.operations.read().await;
        self.still(&account)?;
        let same = |current: &Arc<Publication>| Arc::ptr_eq(current, &publication);
        if account.publication(id).as_ref().is_some_and(same) {
            publication.cancel.cancel();
            let incarnation = publication.sharing.read().await.local.incarnation_id;
            self.delete_session(id, incarnation).await?;
            let active = &mut account.state().publications;
            if active.get(&id).is_some_and(same) {
                active.remove(&id);
            }
        }
        Ok(())
    }

    /// Follows what the server says about a session of this computer. Says no when the answer
    /// came in the middle of another change and was left out.
    pub(in crate::network) async fn observe_publication(
        &self,
        publication: &Publication,
        credentials: &Credentials,
        dto: &SessionDto,
    ) -> Result<bool> {
        let local = {
            let info = &publication.sharing.read().await.local;
            if !info.matches(dto, credentials) {
                return Err(Error::Stale);
            }
            (info.project_id, info.project_sequence)
        };
        let change = self.project_change(credentials, local, dto).await;
        credentials.check()?;
        let mut sharing = publication.sharing.write().await;
        let Sharing {
            local: info,
            reported: previous,
        } = &mut *sharing;
        if previous.authorization_revision > dto.authorization_revision
            || (info.project_id, info.project_sequence) != local
            || publication.pending_revocations.try_lock().is_err()
        {
            return Ok(false);
        }
        info.name.clone_from(&dto.name);
        let changed = follow_sharing(info, dto, change)
            || previous.authorization_revision != dto.authorization_revision
            || previous.close_request != dto.close_request;
        previous.clone_from(dto);
        self.report_sharing(credentials, &sharing);
        if changed {
            publication.invalidate();
        }
        Ok(true)
    }

    /// The project and the people that the apps show for a session which this computer hosts.
    /// They differ from the server's when no approved device signed the server's choice.
    pub(super) async fn kept_sharing(
        &self,
        credentials: &Credentials,
        current: &SessionDto,
    ) -> Result<Option<(Option<Uuid>, Vec<String>)>> {
        let Some(publication) = credentials.account.publication(current.id) else {
            return Ok(None);
        };
        self.observe_publication(&publication, credentials, current)
            .await?;
        let sharing = publication.sharing.read().await;
        let people = sharing.shown().into_iter().collect();
        Ok(Some((sharing.local.project_id, people)))
    }

    // Send in the same order as the writes. The raw session list can arrive late.
    fn report_sharing(&self, credentials: &Credentials, sharing: &Sharing) {
        let info = &sharing.local;
        let sharing = SessionSharing {
            session: info.session_id,
            incarnation: info.incarnation_id,
            shared_with: sharing.shown().into_iter().collect(),
            project: info.project_id,
            project_sequence: info.project_sequence,
        };
        self.emit_as(credentials, NetworkEvent::Sharing(sharing));
    }

    /// Takes a person out of every session at once, before the server hears of it.
    pub(super) async fn exclude_friend(&self, account: &Account, user: &str) {
        for publication in account.publications() {
            let mut pending = publication.pending_revocations.lock().await;
            let mut sharing = publication.sharing.write().await;
            if sharing.local.project_id.is_none() && sharing.local.shared_with.remove(user) {
                *pending = true;
                drop(sharing);
                publication.invalidate();
            }
        }
    }

    pub(super) async fn set_shares(
        &self,
        command: &Command,
        reviewed: &[String],
        users: &[String],
    ) -> Result<()> {
        let id = named(command.session_id().unwrap_or_default())?;
        let incarnation = named(command.incarnation_id().unwrap_or_default())?;
        let [reviewed, users] =
            [reviewed, users].map(|users| users.iter().cloned().collect::<BTreeSet<_>>());
        let credentials = self.credentials()?;
        self.require_trusted_friends(&credentials, &users).await?;
        let publication = credentials
            .account
            .publication(id)
            .ok_or_else(|| Error::Text(crate::runtime::hosted_elsewhere()))?;
        let mut pending = publication.pending_revocations.lock().await;
        let mut sharing = publication.sharing.write().await;
        let current = sharing.reported.clone();
        let info = &mut sharing.local;
        if info.incarnation_id != incarnation || !info.matches(&current, &credentials) {
            return Err(Error::Stale);
        }
        if info.project_id.is_some() || current.project_id.is_some() {
            return Err(Error::Text(crate::runtime::shared_with_project()));
        }
        if reviewed != info.shared_with
            || !info
                .shared_with
                .iter()
                .all(|user| current.shared_with.contains(user))
        {
            return Err(Error::Text(crate::runtime::sharing_changed()));
        }

        // Revoke locally before sending. Only a confirmed write can add anyone.
        info.shared_with.retain(|user| users.contains(user));
        *pending = true;
        self.report_sharing(&credentials, &sharing);
        drop(sharing);
        publication.invalidate();
        self.write_shares(&publication, &credentials, &current, users)
            .await?;
        *pending = false;
        Ok(())
    }

    async fn write_shares(
        &self,
        publication: &Publication,
        credentials: &Credentials,
        current: &SessionDto,
        mut users: BTreeSet<String>,
    ) -> Result<()> {
        // Use the revision of the reviewed list. Fetching a new revision for an old
        // selection would invite back someone who left while the sheet was open.
        let dto = self.put_members(credentials, current, &users).await?;
        credentials.check()?;
        let mut sharing = publication.sharing.write().await;
        if !sharing.local.matches(&dto, credentials)
            || dto.project_id.is_some()
            || publication.cancel.is_cancelled()
        {
            return Err(Error::Stale);
        }
        users.retain(|user| dto.shared_with.contains(user));
        sharing.local.shared_with = users;
        sharing.reported = dto;
        self.report_sharing(credentials, &sharing);
        publication.invalidate();
        Ok(())
    }

    async fn put_members(
        &self,
        credentials: &Credentials,
        current: &SessionDto,
        users: &BTreeSet<String>,
    ) -> Result<SessionDto> {
        credentials.device().ask(Method::PUT, &format!("api/sessions/{}/members", current.id), json!({
                "incarnationId":current.incarnation_id, "expectedRevision":current.authorization_revision,
                "userIds": users
            })).await
    }

    pub(super) async fn reconcile_shares(&self) -> Result<()> {
        let mut changed = false;
        let mut failure = None;
        for publication in self.account().publications() {
            match self.finish_revocations(&publication).await {
                Ok(finished) => changed |= finished,
                // The other sessions would only wait for the same silent server.
                Err(error) if error.unanswered() => {
                    failure = Some(error);
                    break;
                }
                Err(error) => failure = failure.or(Some(error)),
            }
        }
        if changed {
            let credentials = self.credentials()?;
            let event = self.session_event().await?;
            self.emit_as(&credentials, event);
        }
        failure.map_or(Ok(()), Err)
    }

    async fn finish_revocations(&self, publication: &Publication) -> Result<bool> {
        let mut pending = publication.pending_revocations.lock().await;
        if !*pending {
            return Ok(false);
        }
        let credentials = self.credentials()?;
        let info = publication.sharing.read().await.local.clone();
        let current = self.read_session(&credentials, info.session_id).await?;
        if !info.matches(&current, &credentials) {
            return Err(Error::Stale);
        }
        if current.project_id.is_none() && info.project_id.is_none() {
            let retained = current
                .shared_with
                .iter()
                .filter(|id| info.shared_with.contains(*id))
                .cloned()
                .collect::<BTreeSet<_>>();
            if retained.len() != current.shared_with.len() {
                self.write_shares(publication, &credentials, &current, retained)
                    .await?;
            }
        }
        *pending = false;
        Ok(true)
    }
}

impl Sharing {
    /// The people of the project that both sides name, or else the owner's own choice.
    pub(super) fn shown(&self) -> BTreeSet<String> {
        let project = self.local.project_id;
        if project.is_some() && project == self.reported.project_id {
            self.reported.shared_with.iter().cloned().collect()
        } else {
            self.local.shared_with.clone()
        }
    }
}

/// The server can narrow `shared_with` but cannot add recipients to it.
pub(super) fn follow_sharing(
    info: &mut LocalPublication,
    dto: &SessionDto,
    change: Option<(Option<Uuid>, u64)>,
) -> bool {
    if let Some((project, sequence)) = change {
        if info.project_id != project {
            info.shared_with.clear();
        }
        info.project_id = project;
        info.project_sequence = sequence;
    }
    let before = info.shared_with.len();
    info.shared_with
        .retain(|user| dto.shared_with.contains(user));
    info.shared_with.len() != before
}

pub(crate) fn publication_body(
    info: &LocalPublication,
    device_id: &str,
    project: Option<Uuid>,
) -> Value {
    json!({
        "id": info.session_id,
        "incarnationId": info.incarnation_id,
        "name": info.name,
        "hostDeviceId": device_id,
        "hostName": host_label(),
        "projectId": project,
        "restoredFrom": info.restored_from,
        "dosi": info.dosi,
    })
}

#[cfg(test)]
mod tests;
