//! The address of Codex's server for each session.

use std::{path::Path, sync::Arc, time::Duration};

use tokio_util::{sync::CancellationToken, task::TaskTracker};
use uuid::Uuid;

#[cfg(target_os = "macos")]
use super::Packages;
use super::{NAME, ServerAddress, address, serve};
use crate::chat::host::{pictures::Cache, room::ChatHandle};

/// Where the chats of this computer find the servers of Codex. Each session has one.
#[derive(Clone)]
pub(in crate::chat::host) struct Addresses {
    namespace: Arc<str>,
    #[cfg(target_os = "macos")]
    packages: Arc<Packages>,
    served: TaskTracker,
}

impl Addresses {
    pub(in crate::chat::host) async fn new(namespace: Arc<str>, _root: &Path) -> Option<Self> {
        Self::endpoints(&namespace, Uuid::max())?;
        Some(Self {
            namespace,
            #[cfg(target_os = "macos")]
            packages: Packages::open(_root).await,
            served: TaskTracker::new(),
        })
    }

    pub(in crate::chat::host) fn serve(
        &self,
        session: Uuid,
        chat: &ChatHandle,
        pictures: Option<Arc<Cache>>,
        stop: CancellationToken,
    ) -> Option<String> {
        let (endpoint, server) = Self::endpoints(&self.namespace, session)?;
        let address = address(endpoint.address())?;
        self.served.spawn(serve(
            endpoint,
            ServerAddress {
                socket: server.address().to_owned(),
                #[cfg(target_os = "macos")]
                packages: Arc::clone(&self.packages),
            },
            chat.downgrade(),
            stop,
            pictures,
        ));
        Some(address)
    }

    pub(in crate::chat::host) async fn shutdown(&self) {
        self.served.close();
        drop(tokio::time::timeout(Duration::from_secs(3), self.served.wait()).await);
    }

    fn endpoints(
        namespace: &str,
        session: Uuid,
    ) -> Option<(kodosi_os::ipc::Endpoint, kodosi_os::ipc::Endpoint)> {
        let name = session.simple().to_string();
        let name = &name[name.len() - 16..];
        let start = NAME;
        Some((
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}")).ok()?,
            kodosi_os::ipc::Endpoint::socket_file(namespace, &format!("{start}{name}-s")).ok()?,
        ))
    }

    /// The address of the servers without the end that a session adds.
    pub(in crate::chat::host) fn prefix(&self) -> Option<String> {
        let folder = kodosi_os::ipc::private_dir(&self.namespace).ok()?;
        address(&folder.join(NAME))
    }
}
