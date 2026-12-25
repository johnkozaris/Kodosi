//! Another device that comes to this computer straight or over the relay.

use std::{
    net::SocketAddr,
    sync::{Arc, Weak},
    time::Duration,
};

use noq::VarInt;
use tokio::sync::oneshot;
use uuid::Uuid;

use super::{
    ARRIVAL, Bound, Peers, REFUSED, RELAY_HEAD_START, TAKEN,
    bound::{DIAL, MOST_CONNECTIONS, identity},
    lane::{Lane, Use},
    networks::usable,
};
use crate::protocol::ComputerSystem;

const MOST_HANDSHAKES: usize = 32;
const PUNCH_SPACING: Duration = Duration::from_millis(100);

impl Peers {
    pub(in super::super) fn expect(self: &Arc<Self>, viewer_key: &[u8], pipe: Uuid) -> Expected {
        let (sender, lane) = oneshot::channel();
        let key = (viewer_key.to_vec(), pipe);
        if let Ok(mut expected) = self.expected.lock() {
            expected.insert(key.clone(), sender);
        }
        Expected {
            peers: Arc::clone(self),
            key,
            lane,
        }
    }
}

pub(in super::super) struct Expected {
    peers: Arc<Peers>,
    key: (Vec<u8>, Uuid),
    lane: oneshot::Receiver<Lane>,
}

impl Expected {
    pub(in super::super) async fn meet(mut self, theirs: &[SocketAddr]) -> Option<Lane> {
        let bound = self.peers.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        let joined = bound
            .arrived
            .lock()
            .ok()?
            .get(&self.key.0)
            .is_some_and(|joined| joined.open());
        let targets = punched(
            &usable(theirs, &(self.peers.networks)(), dual),
            ComputerSystem::this(),
        );
        let relay = async {
            if !targets.is_empty() || joined {
                tokio::time::sleep(RELAY_HEAD_START).await;
            }
            self.peers.wait_relay_route(self.key.1, &bound).await;
            std::future::pending::<()>().await;
        };
        let punch = async {
            if !joined && !targets.is_empty() {
                let until = tokio::time::Instant::now() + DIAL;
                while tokio::time::Instant::now() < until {
                    for address in &targets {
                        drop(bound.socket.send_to(*address, &[0]));
                    }
                    tokio::time::sleep(PUNCH_SPACING).await;
                }
            }
            std::future::pending::<()>().await;
        };
        let arrived = tokio::select! {
            lane = tokio::time::timeout(ARRIVAL, &mut self.lane) => lane.ok().and_then(std::result::Result::ok),
            () = punch => None,
            () = relay => None,
        };
        self.peers.release_unused_relay(self.key.1, &bound);
        arrived
    }
}

fn punched(usable: &[(SocketAddr, bool)], system: ComputerSystem) -> Vec<SocketAddr> {
    usable
        .iter()
        // Without local network access, a Mac loses a local device's packets if it sends first.
        .filter(|(_, own_network)| !own_network || system != ComputerSystem::Mac)
        .map(|(address, _)| *address)
        .collect()
}

impl Drop for Expected {
    fn drop(&mut self) {
        self.lane.close();
        if let Ok(mut expected) = self.peers.expected.lock()
            && expected
                .get(&self.key)
                .is_some_and(oneshot::Sender::is_closed)
        {
            expected.remove(&self.key);
        }
    }
}

pub(super) async fn accept(peers: Weak<Peers>, bound: Weak<Bound>, endpoint: noq::Endpoint) {
    while let Some(incoming) = endpoint.accept().await {
        let expecting = peers
            .upgrade()
            .zip(bound.upgrade())
            .is_some_and(|(peers, socket)| {
                socket
                    .arrived
                    .lock()
                    .is_ok_and(|arrived| arrived.len() < MOST_CONNECTIONS)
                    && peers
                        .expected
                        .lock()
                        .is_ok_and(|expected| !expected.is_empty())
            });
        if !expecting {
            incoming.refuse();
            continue;
        }
        tokio::spawn(welcome(Weak::clone(&peers), Weak::clone(&bound), incoming));
    }
}

async fn welcome(peers: Weak<Peers>, bound: Weak<Bound>, incoming: noq::Incoming) {
    let from = incoming.remote_address();
    let Ok(Ok(connection)) = tokio::time::timeout(ARRIVAL, incoming).await else {
        return;
    };
    let Ok(key) = identity(&connection) else {
        connection.close(VarInt::from_u32(1), b"");
        return;
    };
    let joined = {
        let Some((peers, bound)) = peers.upgrade().zip(bound.upgrade()) else {
            return;
        };
        let Ok(expected) = peers.expected.lock() else {
            return;
        };
        if !expected
            .iter()
            .any(|((device, _), sender)| *device == key && !sender.is_closed())
        {
            connection.close(VarInt::from_u32(1), b"");
            return;
        }
        let Some(joined) = bound.register(&bound.arrived, key.clone(), connection.clone(), from)
        else {
            return;
        };
        joined
    };
    let handshakes = Arc::new(tokio::sync::Semaphore::new(MOST_HANDSHAKES));
    while let Ok((mut send, mut receive)) = connection.accept_bi().await {
        let Ok(permit) = Arc::clone(&handshakes).acquire_owned().await else {
            return;
        };
        let peers = Weak::clone(&peers);
        let key = key.clone();
        let joined = Arc::clone(&joined);
        tokio::spawn(async move {
            let _permit = permit;
            let mut pipe = [0; 16];
            if !matches!(
                tokio::time::timeout(ARRIVAL, receive.read_exact(&mut pipe)).await,
                Ok(Ok(()))
            ) {
                return;
            }
            let Some(peers) = peers.upgrade() else {
                return;
            };
            let waiting = peers
                .expected
                .lock()
                .ok()
                .and_then(|mut expected| expected.remove(&(key, Uuid::from_bytes(pipe))));
            let Some(waiting) = waiting else {
                drop(tokio::time::timeout(ARRIVAL, send.write_all(&[REFUSED])).await);
                return;
            };
            if matches!(
                tokio::time::timeout(ARRIVAL, send.write_all(&[TAKEN])).await,
                Ok(Ok(()))
            ) {
                let _taken = waiting.send(Lane::quic(send, receive, Use::new(&joined)));
            }
        });
    }
}
