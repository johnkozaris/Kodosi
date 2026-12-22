//! Which sessions of this computer the server lists for other devices.

use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use super::{MAX_JOBS, MAX_SESSIONS, Runtime, completion::Completion};
use crate::{Error, Result, network::LocalPublication};

const MAX_PUBLICATIONS_IN_FLIGHT: usize = 8;

pub(crate) fn not_published() -> crate::text::Text {
    text!("Remote access is still connecting. Try again when this device is online and approved.")
}

impl Runtime {
    pub(super) fn publish_locals(&mut self) {
        let Some(identity) = self.network.identity() else {
            return;
        };
        if !identity.enrolled {
            return;
        }
        let published = self.local.values().filter(|local| local.published).count();
        let available = MAX_PUBLICATIONS_IN_FLIGHT
            .saturating_sub(self.publications.publishing.len())
            .min(MAX_JOBS.saturating_sub(self.jobs.len()))
            .min(MAX_SESSIONS.saturating_sub(
                published + self.publications.publishing.len() + self.publications.retiring.len(),
            ));
        let ids = self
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
            self.publish(id, self.local[&id].publication(id));
        }
        let waiting = self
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
        (info, host_requests, output, attention): (
            LocalPublication,
            mpsc::Sender<crate::network::HostRequest>,
            broadcast::Receiver<crate::network::PublishedFrame>,
            crate::network::PublishedMark,
        ),
    ) {
        let network = self.network.clone();
        let generation = self.scope.network_generation;
        self.publications.publishing.insert(id);
        self.spawn(async move {
            let incarnation = info.incarnation_id;
            let result = if network.generation() == generation {
                network
                    .publish(info, host_requests, output, attention)
                    .await
            } else {
                Err(crate::network::Error::Stale)
            };
            Completion::Published {
                id,
                incarnation,
                refused: matches!(
                    result,
                    Err(crate::network::Error::Backend {
                        status: 403 | 404,
                        ..
                    })
                ),
                result: result.map_err(Error::from),
            }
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
            self.spawn(async move {
                let result = if network.generation() == generation {
                    network.unpublish(id).await.map_err(Error::from)
                } else {
                    Err(Error::Stale)
                };
                Completion::Unpublished { id, result }
            });
        }
    }
}

impl Runtime {
    pub(super) fn require_publication(&mut self, id: Uuid) -> Result<()> {
        if self.local.get(&id).is_some_and(|local| !local.published) {
            self.publish_locals();
            return Err(Error::Refused(not_published()));
        }
        Ok(())
    }

    pub(super) fn published(
        &mut self,
        id: Uuid,
        incarnation: Uuid,
        refused: bool,
        result: Result<()>,
        current: bool,
    ) {
        if !current {
            return;
        }
        self.publications.publishing.remove(&id);
        match result {
            Ok(()) => {
                if let Some(local) = self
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
                if let Some(local) = self.local.get_mut(&id).filter(|local| {
                    refused
                        && (local.entry.project_id.is_some() || !local.entry.shared_with.is_empty())
                }) {
                    tracing::warn!(%id, %error, "the terminal is private now: the server refused its project or people");
                    local.set_project(id, None, &mut self.mentions);
                    local.entry.shared_with.clear();
                    self.publish_catalog();
                }
            }
        }
    }
}
