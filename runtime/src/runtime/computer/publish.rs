//! Which sessions of this computer the server lists for other devices.

use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use super::{MAX_JOBS, MAX_SESSIONS, Runtime};
use crate::{
    Error, Result,
    network::{self, LocalPublication, SessionSharing},
};

const MAX_PUBLICATIONS_IN_FLIGHT: usize = 8;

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
        let available = MAX_PUBLICATIONS_IN_FLIGHT
            .saturating_sub(self.publications.publishing.len())
            .min(MAX_JOBS.saturating_sub(self.jobs.len()))
            .min(MAX_SESSIONS.saturating_sub(
                published + self.publications.publishing.len() + self.publications.retiring.len(),
            ));
        let ids = self
            .here
            .local
            .iter()
            .filter(|(id, local)| {
                !local.published
                    && !local.terminal.is_closed()
                    && !self.publications.publishing.contains(id)
            })
            .take(available)
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            self.publish(id, self.here.local[&id].publication(id));
        }
        let waiting = self
            .here
            .dosi_canvas
            .as_ref()
            .filter(|canvas| {
                !canvas.published && !self.publications.publishing.contains(&canvas.id)
            })
            .filter(|_| self.jobs.len() < MAX_JOBS)
            .map(|canvas| (canvas.id, canvas.publication()));
        if let Some((id, publication)) = waiting {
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
        self.publications.publishing.insert(id);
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
        let ids = self
            .publications
            .retiring
            .iter()
            .filter(|id| !self.publications.unpublishing.contains(id))
            .take(available)
            .copied()
            .collect::<Vec<_>>();
        for id in ids {
            let network = self.network.clone();
            let generation = self.scope.network_generation;
            self.publications.unpublishing.insert(id);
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
        local.entry.shared_with = sharing.shared_with;
        if !self.publications.administering.contains(&id) {
            let project = sharing.project.map(|project| project.to_string());
            local.set_project(id, project, &mut self.here.mentions);
        }
        local.project_sequence = sharing.project_sequence;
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
        self.publications.publishing.remove(&id);
        match result {
            Ok(()) => {
                if let Some(local) = self
                    .here
                    .local
                    .get_mut(&id)
                    .filter(|local| local.terminal.incarnation_id == incarnation)
                {
                    local.published = true;
                    if let Some(identity) = self.network.identity() {
                        local.entry.owner_user_id = Some(identity.user_id);
                        local.entry.host_device_id = Some(identity.device_id);
                    }
                    self.publish_catalog();
                } else if !self.dosi_canvas_published(id, incarnation) {
                    self.publications.retiring.insert(id);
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
                if let Some(local) = self.here.local.get_mut(&id).filter(|local| {
                    refused
                        && (local.entry.project_id.is_some() || !local.entry.shared_with.is_empty())
                }) {
                    tracing::warn!(%id, %error, "the terminal is private now: the server refused its project or people");
                    local.set_project(id, None, &mut self.here.mentions);
                    local.entry.shared_with.clear();
                    self.publish_catalog();
                }
            }
        }
    }
}
