//! Which sessions of this computer the server lists for other devices.

use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use super::{MAX_JOBS, Runtime};
use crate::{
    Error, Result,
    network::{self, LocalPublication, SessionSharing},
};

pub(crate) fn not_published() -> crate::text::Text {
    text!("Remote access is still connecting. Try again when this device is online and approved.")
}

impl Runtime {
    pub(in crate::runtime) fn publish_locals(&mut self) {
        let Some(identity) = self.network.identity() else {
            return;
        };
        if !identity.enrolled {
            return;
        }
        let published = self
            .here
            .local
            .values()
            .filter(|local| local.published)
            .count();
        let jobs = MAX_JOBS.saturating_sub(self.jobs.len());
        let available = self.publications.room(published).min(jobs);
        let ids = self
            .here
            .local
            .iter()
            .filter(|(id, local)| {
                !local.published
                    && !local.terminal.is_closed()
                    && !self.publications.publishes(**id)
            })
            .take(available)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            self.publish(id, self.here.local[&id].publication(id));
        }
        let dosi = self.here.dosi_canvas.unpublished();
        if let Some(id) = dosi
            && !self.publications.publishes(id)
            && self.jobs.len() < MAX_JOBS
            && let Some(publication) = self.here.dosi_canvas.publication()
        {
            self.publish(id, publication);
        }
    }

    fn publish(
        &mut self,
        id: Uuid,
        (info, host_requests, output, status): (
            LocalPublication,
            mpsc::Sender<crate::network::HostRequest>,
            broadcast::Receiver<crate::network::PublishedFrame>,
            crate::network::PublishedStatus,
        ),
    ) {
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.publications.publish(id);
        let incarnation = info.incarnation_id;
        let publishing = async move {
            if network.generation() != generation {
                return Err(network::Error::Stale);
            }
            network.publish(info, host_requests, output, status).await
        };
        self.spawn_for_person(publishing, move |runtime, result| {
            runtime.published(id, incarnation, result);
        });
    }

    pub(super) fn retire_publications(&mut self) {
        let available = MAX_JOBS.saturating_sub(self.jobs.len());
        for id in self.publications.to_retire(available) {
            let network = self.network.clone();
            let generation = self.scope.network_generation;
            self.publications.unpublish(id);
            let ending = async move {
                if network.generation() != generation {
                    return Err(Error::Stale);
                }
                network.unpublish(id).await.map_err(Error::from)
            };
            self.spawn_for_person(ending, move |runtime, result| {
                runtime.unpublished(id, result);
            });
        }
    }
}

impl Runtime {
    pub(in crate::runtime) fn sharing_changed(&mut self, sharing: SessionSharing) {
        let id = sharing.session;
        let Some(local) = self
            .here
            .local
            .get_mut(&id)
            .filter(|local| local.terminal.incarnation_id == sharing.incarnation)
        else {
            return;
        };
        let project = sharing.project.map(|project| project.to_string());
        let decides = !self.publications.administers(id);
        // It comes with every list of the server, mostly as it was.
        if local.access.people == sharing.shared_with
            && local.access.project_sequence == sharing.project_sequence
            && (local.access.project == project || !decides)
        {
            return;
        }
        local.access.people = sharing.shared_with;
        if decides {
            local.set_project(id, project, &mut self.here.mentions);
        }
        local.access.project_sequence = sharing.project_sequence;
        self.publish_catalog();
    }

    pub(in crate::runtime) fn require_publication(&mut self, id: Uuid) -> Result<()> {
        if self
            .here
            .local
            .get(&id)
            .is_some_and(|local| !local.published)
        {
            self.publish_locals();
            return Err(Error::Refused(not_published()));
        }
        Ok(())
    }

    pub(super) fn published(&mut self, id: Uuid, incarnation: Uuid, result: network::Result<()>) {
        self.publications.published(id);
        match result {
            Ok(()) => {
                if let Some(local) = self
                    .here
                    .local
                    .get_mut(&id)
                    .filter(|local| local.terminal.incarnation_id == incarnation)
                {
                    local.published = true;
                    self.publish_catalog();
                } else if !self.dosi_canvas_published(id, incarnation) {
                    self.publications.retire(id, true);
                }
            }
            Err(error) => {
                tracing::debug!(%id, %error, "local session publication deferred");
                let refused = matches!(
                    error,
                    network::Error::Backend {
                        status: 403 | 404,
                        ..
                    }
                );
                let local = self.here.local.get_mut(&id);
                if let Some(local) = local.filter(|local| refused && local.access.is_shared()) {
                    tracing::warn!(%id, %error, "the terminal is private now: the server refused its project or people");
                    local.set_project(id, None, &mut self.here.mentions);
                    local.access.people.clear();
                    self.publish_catalog();
                }
            }
        }
    }
}
