//! How this device opens a session of another computer.

use std::{sync::Arc, time::Duration};

use tokio::sync::mpsc;
use uuid::Uuid;

use super::{
    channel::{self, Channel},
    route::{self, Finder, Paths, Role, Route},
    typing::{self, TypingLine},
    wire::Frame,
};
use crate::network::{
    BackendClient, Error, RemoteConnection, Result,
    http::Credentials,
    untrusted,
    wire::{self, SessionDto},
};

mod answers;
mod screen;
mod upload;
mod viewer;

use viewer::Viewer;

pub(crate) async fn connect(
    network: BackendClient,
    credentials: Credentials,
    id: Uuid,
    typing: Arc<TypingLine>,
) -> Result<RemoteConnection> {
    if !credentials.enrolled {
        return Err(Error::EnrollmentRequired);
    }
    let cancellation = credentials.account.view();
    let opened = async {
        let (mut dto, kept) = network.known_session(&credentials, id).await?;
        let (channel, public, paths, pipe) = match open(&network, &credentials, &dto).await {
            Err(
                Error::Stale
                | Error::Backend {
                    status: 404 | 409, ..
                },
            ) if kept => {
                dto = network.fetch_session(&credentials, id).await?;
                open(&network, &credentials, &dto).await?
            }
            opened => opened?,
        };
        Ok::<_, Error>((dto, channel, public, paths, pipe))
    };
    let (dto, channel, public, paths, pipe) = cancellation
        .run_until_cancelled(opened)
        .await
        .ok_or(Error::Stale)??;
    let (updates_tx, updates) = mpsc::channel(128 + 1);
    let (commands, commands_rx) = mpsc::channel(128);
    let session = dto.clone().into();
    let cancel = cancellation.clone();
    let peers = network.peers(&credentials)?;
    let own = dto.owner_user_id == credentials.user_id;
    let (late, path, link) = (paths.late(), paths.path(), paths.link());
    let finder = Finder::viewer(
        peers,
        paths,
        (public.clone(), pipe, own),
        Arc::clone(&network.inner.link),
    );
    let mut viewer = Viewer::new(
        channel,
        commands_rx,
        updates_tx,
        finder,
        Arc::clone(&typing),
        (late, path, link),
        !dto.dosi,
    )?;
    tokio::spawn(async move {
        let result = cancel
            .run_until_cancelled(viewer.run(&network, &credentials, &dto, &public))
            .await
            .unwrap_or(Ok(()));
        viewer.finish(&result, &cancel).await;
    });
    Ok(RemoteConnection {
        session,
        typing,
        updates,
        commands,
        cancellation,
    })
}

async fn open(
    network: &BackendClient,
    credentials: &Credentials,
    dto: &SessionDto,
) -> Result<(Channel<Route>, Vec<u8>, Paths, Uuid)> {
    let pipe = network.inner.link.open(dto.id, dto.incarnation_id).await?;
    let id = pipe.id();
    let (route, paths) = Route::new(pipe, Role::Viewer);
    let public = network
        .device_key(
            credentials,
            dto.project_id,
            &dto.owner_user_id,
            &dto.host_device_id,
        )
        .await?
        .ok_or_else(|| Error::Trust(text!("The hosting device is not approved.")))?;
    let mut channel = Channel::connect(
        route,
        &network.peers(credentials)?.keys,
        &dto.host_device_id,
        &public,
    )
    .await?;
    let version = channel.version()?;
    match tokio::time::timeout(Duration::from_secs(20), channel.receive())
        .await
        .map_err(|_| Error::Closed)??
    {
        Some((Frame::Accept(accept), _)) => {
            if accept.protocol_version != version {
                return Err(Error::ChannelVersion {
                    peer_newer: accept.protocol_version > version,
                });
            }
            if (
                accept.session_id,
                accept.incarnation_id,
                accept.host_device_id.as_str(),
                accept.canvas_only,
            ) != (
                dto.id,
                dto.incarnation_id,
                dto.host_device_id.as_str(),
                dto.dosi,
            ) {
                return Err(untrusted("The host answered for another session."));
            }
            Ok((channel, public, paths, id))
        }
        Some((Frame::Refuse(refuse), _)) => Err(refuse.into()),
        _ => Err(Error::Closed),
    }
}

async fn host_trusted(
    network: &BackendClient,
    credentials: &Credentials,
    dto: &SessionDto,
    public: &[u8],
) -> Result<()> {
    let current_credentials = network.credentials()?;
    credentials.check()?;
    let current: SessionDto = current_credentials
        .device()
        .get(&format!("api/sessions/{}", dto.id))
        .await?;
    if current.incarnation_id != dto.incarnation_id {
        return Err(Error::Stale);
    }
    let owner = network
        .current_identity(&current_credentials, dto.project_id, &dto.owner_user_id)
        .await?;
    if owner
        .devices
        .get(&dto.host_device_id)
        .is_none_or(|certificate| certificate.sig_public_key != public)
    {
        return Err(Error::Trust(text!(
            "The hosting device is no longer trusted."
        )));
    }
    Ok(())
}
