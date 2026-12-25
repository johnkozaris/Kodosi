//! The one socket of this device for straight connections, and the connections over it.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex as Locked},
    time::Duration,
};

use futures_util::{StreamExt as _, stream::FuturesUnordered};
use noq::VarInt;
use rustls::pki_types::CertificateDer;
use tokio::sync::Mutex;
use uuid::Uuid;

use super::{
    super::channel::device_key,
    STUN_WAIT, UNUSED,
    lane::{Joined, Lane, OpenLane, open_lane},
    relay,
    socket::Demux,
};
use crate::network::Result;

const RELAY_DNS_KEPT: Duration = Duration::from_secs(300);
pub(super) const DIAL: Duration = Duration::from_secs(2);
const DIAL_SPACING: Duration = Duration::from_millis(40);
pub(super) const MOST_CONNECTIONS: usize = 64;
const SERVER_NAME: &str = "kodosi.invalid";

pub(super) type Connections = Locked<HashMap<Vec<u8>, Arc<Joined>>>;

/// The socket of this device, and the connections to others that go over it.
pub(super) struct Bound {
    pub(super) endpoint: noq::Endpoint,
    pub(super) socket: Arc<Demux>,
    client: noq::ClientConfig,
    servers: Mutex<Option<Addresses>>,
    pub(super) reflexive: Mutex<Option<Addresses>>,
    dialed: Connections,
    /// One attempt at a time to reach the same device.
    dialing: Locked<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
    #[cfg(feature = "host")]
    pub(super) arrived: Connections,
}

/// What a look at the relay found, for IPv4 and for IPv6.
pub(super) struct Addresses {
    pub(super) relay: String,
    pub(super) until: tokio::time::Instant,
    pub(super) pair: [Option<SocketAddr>; 2],
}

impl Addresses {
    pub(super) fn current(&self, relay: &str) -> bool {
        self.relay == relay && self.until > tokio::time::Instant::now()
    }
}

impl Bound {
    pub(super) fn new(
        endpoint: noq::Endpoint,
        socket: Arc<Demux>,
        client: noq::ClientConfig,
    ) -> Self {
        Self {
            endpoint,
            socket,
            client,
            servers: Mutex::new(None),
            reflexive: Mutex::new(None),
            dialed: Locked::new(HashMap::new()),
            dialing: Locked::new(HashMap::new()),
            #[cfg(feature = "host")]
            arrived: Locked::new(HashMap::new()),
        }
    }

    pub(super) fn connections(&self) -> impl Iterator<Item = &Connections> {
        let maps = std::iter::once(&self.dialed);
        #[cfg(feature = "host")]
        let maps = maps.chain(std::iter::once(&self.arrived));
        maps
    }

    pub(super) fn register(
        &self,
        connections: &Connections,
        key: Vec<u8>,
        connection: noq::Connection,
        address: SocketAddr,
    ) -> Option<Arc<Joined>> {
        // Several handshakes can finish after the initial capacity and route checks.
        let mut connections = connections.lock().ok()?;
        if (connections.len() >= MOST_CONNECTIONS && !connections.contains_key(&key))
            || (relay::is_stand_in(address) && self.socket.bound(address).is_none())
        {
            connection.close(VarInt::from_u32(1), b"");
            return None;
        }
        let joined = Joined::new(connection, address);
        connections.insert(key, Arc::clone(&joined));
        Some(joined)
    }

    pub(super) async fn servers(&self, relay: &str) -> [Option<SocketAddr>; 2] {
        let mut servers = self.servers.lock().await;
        if let Some(known) = servers.as_ref().filter(|known| known.current(relay)) {
            return known.pair;
        }
        let Ok(Ok(found)) = tokio::time::timeout(STUN_WAIT, tokio::net::lookup_host(relay)).await
        else {
            return [None, None];
        };
        let mut pair = [None, None];
        for address in found {
            pair[usize::from(address.is_ipv6())].get_or_insert(address);
        }
        *servers = Some(Addresses {
            relay: relay.to_owned(),
            until: tokio::time::Instant::now() + RELAY_DNS_KEPT,
            pair,
        });
        pair
    }

    pub(super) async fn reach_at(
        &self,
        host_key: &[u8],
        candidates: Vec<(SocketAddr, bool)>,
        pipe: Uuid,
    ) -> Option<Lane> {
        let turn = {
            let mut dialing = self.dialing.lock().ok()?;
            Arc::clone(dialing.entry(host_key.to_vec()).or_default())
        };
        let _turn = turn.lock().await;
        let mut kept = self
            .dialed
            .lock()
            .ok()?
            .get(host_key)
            .filter(|joined| joined.open())
            .map(Arc::clone);
        if let Some(stand_in) = kept.as_ref().and_then(|joined| joined.stand_in)
            && self.socket.bound(stand_in).is_none()
            && let Some(stale) = kept.take()
        {
            stale.connection.close(VarInt::from_u32(0), b"");
        }
        if let Some(joined) = kept {
            match open_lane(&joined, pipe).await {
                OpenLane::Opened(lane) => return Some(lane),
                OpenLane::Refused => return None,
                OpenLane::Broken => joined.connection.close(VarInt::from_u32(0), b""),
            }
        }
        let joined = self.dial(host_key, candidates).await?;
        match open_lane(&joined, pipe).await {
            OpenLane::Opened(lane) => Some(lane),
            OpenLane::Refused | OpenLane::Broken => None,
        }
    }

    async fn dial(
        &self,
        host_key: &[u8],
        candidates: Vec<(SocketAddr, bool)>,
    ) -> Option<Arc<Joined>> {
        if self.dialed.lock().ok()?.len() >= MOST_CONNECTIONS {
            return None;
        }
        let attempts = candidates
            .into_iter()
            .zip(0_u32..)
            .map(|((address, lan), index)| async move {
                tokio::time::sleep(DIAL_SPACING * index).await;
                let connection = self
                    .endpoint
                    .connect_with(self.client.clone(), address, SERVER_NAME)
                    .ok()?
                    .await
                    .ok()?;
                (identity(&connection).ok()?.as_slice() == host_key)
                    .then_some((connection, lan, address))
            })
            .collect::<FuturesUnordered<_>>();
        let (connection, lan, address) = tokio::time::timeout(DIAL, first(attempts))
            .await
            .ok()
            .flatten()?;
        if relay::is_stand_in(address) {
            tracing::info!("this device reached another device through the relay");
        } else {
            tracing::info!(
                lan,
                "this device reached another device of its person straight"
            );
        }
        self.register(&self.dialed, host_key.to_vec(), connection, address)
    }

    /// Closes the connections that nobody used for a while. Says whether any stays.
    pub(super) fn trim(&self) -> bool {
        let now = tokio::time::Instant::now();
        let keep = |_: &Vec<u8>, joined: &mut Arc<Joined>| {
            if joined.open() && joined.unused_for(now) >= UNUSED {
                joined.connection.close(VarInt::from_u32(0), b"");
            }
            joined.open()
        };
        let mut busy = false;
        for connections in self.connections() {
            if let Ok(mut current) = connections.lock() {
                current.retain(keep);
                busy |= !current.is_empty();
            }
        }
        if let Ok(mut dialing) = self.dialing.lock() {
            dialing.retain(|_, turn| Arc::strong_count(turn) > 1);
        }
        busy
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.endpoint.close(VarInt::from_u32(0), b"");
    }
}

async fn first<T>(mut attempts: FuturesUnordered<impl Future<Output = Option<T>>>) -> Option<T> {
    while let Some(attempt) = attempts.next().await {
        if attempt.is_some() {
            return attempt;
        }
    }
    None
}

/// The key with which the other device proved who it is.
pub(super) fn identity(connection: &noq::Connection) -> Result<Vec<u8>> {
    let certificates = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok());
    device_key(
        certificates
            .as_deref()
            .and_then(|certificates| certificates.first()),
    )
}
