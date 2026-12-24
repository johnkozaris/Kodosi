//! The one app of a data folder that has the window. Later starts hand it what they were asked to open.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use super::{
    HELLO_TIMEOUT,
    framing::{FrameReader, read_json, write_json},
    server::{Door, LocalServer, local_error, role_endpoint},
};
use crate::{Error, Result};

pub const MAX_ACTIVATION_BYTES: usize = 16 * 1024;
const ACTIVATION_VERSION: u32 = 1;
const MAX_PENDING_ACTIVATIONS: usize = 16;
const FORWARD_RETRY: Duration = Duration::from_millis(50);

pub struct AppClaim {
    root: PathBuf,
    _lock: File,
}

pub fn claim_app(root: &Path) -> Result<Option<AppClaim>> {
    let root = kodosi_os::fs::canonicalize(root)?;
    let lock = kodosi_os::fs::open_private(&root.join("app.lock")).map_err(local_error)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(AppClaim { root, _lock: lock })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(error)) => Err(error.into()),
    }
}

#[derive(Debug, Deserialize)]
struct ActivationRequest {
    version: u32,
    activation: Value,
}

#[derive(Debug, Serialize, Deserialize)]
struct ActivationReply {
    version: u32,
    accepted: bool,
}

pub async fn serve_activations(
    claim: AppClaim,
    deliver: impl Fn(Vec<u8>) -> bool + Send + Sync + 'static,
) -> Result<LocalServer> {
    let mut launches = Door::open(&claim.root, "app", MAX_PENDING_ACTIVATIONS).await?;
    let mut helpers = Door::open(&claim.root, "desktop", 1).await?;
    let deliver = Arc::new(deliver);
    Ok(LocalServer::start(|stop| async move {
        let mut requests = JoinSet::new();
        loop {
            tokio::select! {
                biased;
                () = stop.cancelled() => break,
                (pipe, place) = helpers.client() => {
                    let root = claim.root.clone();
                    requests.spawn(async move {
                        let _place = place;
                        drop(super::desktop::serve(&root, pipe).await);
                    });
                }
                (stream, place) = launches.client() => {
                    let deliver = Arc::clone(&deliver);
                    requests.spawn(async move {
                        let _place = place;
                        if let Err(error) = receive(stream, &*deliver).await {
                            tracing::debug!(%error, "activation request failed");
                        }
                    });
                },
                _ = requests.join_next(), if !requests.is_empty() => {}
            }
        }
        requests.shutdown().await;
        // The endpoints go before the claim, so that the next owner can open them.
        drop((launches, helpers));
        drop(claim);
    }))
}

async fn receive(
    stream: kodosi_os::ipc::Stream,
    deliver: &(impl Fn(Vec<u8>) -> bool + Sync),
) -> Result<()> {
    let mut reader = FrameReader::up_to(MAX_ACTIVATION_BYTES + 64, stream);
    let request: ActivationRequest = tokio::time::timeout(HELLO_TIMEOUT, read_json(&mut reader))
        .await
        .map_err(|_| Error::Other("activation request timed out".into()))??;
    let accepted = request.version == ACTIVATION_VERSION && request.activation.is_object();
    if accepted && !deliver(serde_json::to_vec(&request.activation)?) {
        return Ok(());
    }
    write_json(
        &mut reader.input,
        &ActivationReply {
            version: ACTIVATION_VERSION,
            accepted,
        },
    )
    .await
}

pub enum Forwarded {
    Delivered,
    Claimed(AppClaim),
}

pub async fn forward_activation(
    root: &Path,
    activation: &Value,
    within: Duration,
) -> Result<Forwarded> {
    if !activation.is_object() || serde_json::to_vec(activation)?.len() > MAX_ACTIVATION_BYTES {
        return Err(Error::Invalid(
            "an activation must be a JSON object within its bound".into(),
        ));
    }
    let mut activation = activation.clone();
    activation["appVersion"] = json!(crate::PRODUCT_VERSION);
    let activation = &activation;
    let root = kodosi_os::fs::canonicalize(root)?;
    let endpoint = role_endpoint(&root, "app")?;
    let deadline = tokio::time::Instant::now() + within;
    loop {
        if let Some(claim) = claim_app(&root)? {
            return Ok(Forwarded::Claimed(claim));
        }
        match tokio::time::timeout(HELLO_TIMEOUT, send(&endpoint, activation)).await {
            Ok(Ok(true)) => return Ok(Forwarded::Delivered),
            Ok(Ok(false)) => {
                return Err(Error::Refused(text!(
                    "Another version of Kodosi is running. Quit it, then open Kodosi again."
                )));
            }
            Ok(Err(Error::Invalid(message))) => return Err(Error::Invalid(message)),
            Ok(Err(_)) | Err(_) => {}
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(Error::Text(text!(
                "The running Kodosi app did not respond."
            )));
        }
        tokio::time::sleep(FORWARD_RETRY).await;
    }
}

async fn send(endpoint: &kodosi_os::ipc::Endpoint, activation: &Value) -> Result<bool> {
    let mut stream = kodosi_os::ipc::connect(endpoint)
        .await
        .map_err(local_error)?;
    if let Some(pid) = kodosi_os::ipc::peer_pid(&stream) {
        kodosi_os::process::allow_foreground(pid);
    }
    write_json(
        &mut stream,
        &json!({ "version": ACTIVATION_VERSION, "activation": activation }),
    )
    .await?;
    let mut reader = FrameReader::up_to(256, stream);
    let reply: ActivationReply = read_json(&mut reader).await?;
    Ok(reply.accepted)
}
