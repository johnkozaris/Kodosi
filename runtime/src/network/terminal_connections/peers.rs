use std::{
    collections::{HashMap, VecDeque},
    fmt, io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroUsize,
    pin::Pin,
    sync::{
        Mutex as Locked, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicUsize},
    },
    task::{Context, Poll, ready},
};

use futures_util::stream::FuturesUnordered;
#[cfg(feature = "host")]
use noq::crypto::rustls::QuicServerConfig;
use noq::{
    AsyncUdpSocket, TokioRuntime, UdpSender, VarInt,
    crypto::rustls::QuicClientConfig,
    udp::{RecvMeta, Transmit, UdpSocketState},
};
use rustls::{crypto::aws_lc_rs::cipher_suite, pki_types::CertificateDer};
#[cfg(feature = "host")]
use std::sync::atomic::AtomicU16;
use stream::media;
use tokio::{
    io::Interest,
    sync::{Mutex, Notify, watch},
};

use super::{
    channel::{ChannelKeys, device_key},
    scream, *,
};

#[cfg(feature = "host")]
mod arriving;
mod lane;
mod networks;
mod relay;
mod socket;
#[cfg(test)]
pub(super) mod tests;

#[cfg(feature = "host")]
use arriving::accept;
use lane::{Joined, OpenLane, open_lane};
pub(super) use lane::{Lane, LaneEvent, Media};
use networks::{Network, own_networks, usable};
pub(super) use relay::{Grant, RelayPlace};
use socket::{Demux, udp_socket};

const STUN_WAIT: Duration = Duration::from_millis(800);
const STUN_GRACE: Duration = Duration::from_millis(150);
const STUN_KEPT: Duration = Duration::from_secs(30);
const RELAY_DNS_KEPT: Duration = Duration::from_secs(300);
const DIAL: Duration = Duration::from_secs(2);
const RELAY_HEAD_START: Duration = Duration::from_millis(500);
const DIAL_SPACING: Duration = Duration::from_millis(40);
const ARRIVAL: Duration = Duration::from_secs(5);
const KEEP_ALIVE: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(25);
const UNUSED: Duration = Duration::from_mins(1);
const SWEEP: Duration = Duration::from_secs(15);
const MOST_CONNECTIONS: usize = 64;
const MOST_STREAMS: u32 = 256;
const SERVER_NAME: &str = "kodosi.invalid";
const TAKEN: u8 = 1;
const REFUSED: u8 = 0;
const DATAGRAMS_WAITING: usize = 8 * 1024;
const DATAGRAMS_ARRIVING: usize = 4 * 1024 * 1024;
const ACK_AFTER: u32 = 8;
const ACK_DELAY: Duration = Duration::from_millis(5);

pub(crate) struct Peers {
    pub(crate) keys: Arc<ChannelKeys>,
    networks: fn() -> Vec<Network>,
    relay: Locked<Option<String>>,
    grants: Locked<HashMap<Uuid, Option<Grant>>>,
    grants_notify: Notify,
    bound: Mutex<Option<Arc<Bound>>>,
    #[cfg(feature = "host")]
    expected: Locked<HashMap<(Vec<u8>, Uuid), oneshot::Sender<Lane>>>,
    changes: watch::Sender<u64>,
}

type Connections = Locked<HashMap<Vec<u8>, Arc<Joined>>>;

struct Bound {
    endpoint: noq::Endpoint,
    socket: Arc<Demux>,
    client: noq::ClientConfig,
    servers: Mutex<Option<Addresses>>,
    reflexive: Mutex<Option<Addresses>>,
    dialed: Connections,
    dialing: Locked<HashMap<Vec<u8>, Arc<Mutex<()>>>>,
    #[cfg(feature = "host")]
    arrived: Connections,
}

struct Addresses {
    relay: String,
    until: tokio::time::Instant,
    pair: [Option<SocketAddr>; 2],
}

impl Addresses {
    fn current(&self, relay: &str) -> bool {
        self.relay == relay && self.until > tokio::time::Instant::now()
    }
}

impl Bound {
    fn connections(&self) -> impl Iterator<Item = &Connections> {
        let maps = std::iter::once(&self.dialed);
        #[cfg(feature = "host")]
        let maps = maps.chain(std::iter::once(&self.arrived));
        maps
    }

    fn register(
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

    async fn servers(&self, relay: &str) -> [Option<SocketAddr>; 2] {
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
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.endpoint.close(VarInt::from_u32(0), b"");
    }
}

impl Peers {
    pub(crate) fn new(keys: Arc<ChannelKeys>) -> Arc<Self> {
        Self::with(keys, own_networks)
    }

    #[cfg(all(test, feature = "host"))]
    pub(super) fn on_loopback(keys: Arc<ChannelKeys>) -> Arc<Self> {
        let loopback = || {
            vec![Network {
                ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
                mask: IpAddr::V4(Ipv4Addr::new(255, 0, 0, 0)),
            }]
        };
        Self::with(keys, loopback)
    }

    fn with(keys: Arc<ChannelKeys>, networks: fn() -> Vec<Network>) -> Arc<Self> {
        Arc::new(Self {
            keys,
            networks,
            relay: Locked::new(None),
            grants: Locked::new(HashMap::new()),
            grants_notify: Notify::new(),
            bound: Mutex::new(None),
            #[cfg(feature = "host")]
            expected: Locked::new(HashMap::new()),
            changes: watch::Sender::new(0),
        })
    }

    pub(crate) fn relay_at(&self, relay: Option<String>) {
        if let Ok(mut kept) = self.relay.lock() {
            *kept = relay;
        }
    }

    pub(super) async fn addresses(self: &Arc<Self>) -> Vec<SocketAddr> {
        let Ok(bound) = self.bind().await else {
            return Vec::new();
        };
        let Ok(local) = bound.socket.local_addr() else {
            return Vec::new();
        };
        let dual = local.is_ipv6();
        let mut addresses = self.reflexive(&bound, dual).await;
        let mut networks = (self.networks)()
            .into_iter()
            .filter(|network| dual || network.ip.is_ipv4())
            .collect::<Vec<_>>();
        networks.sort_by_key(|network| match network.ip {
            IpAddr::V6(_) => 0,
            IpAddr::V4(ip) if !ip.is_private() => 1,
            IpAddr::V4(ip) if ip.octets()[0] == 172 => 3,
            IpAddr::V4(_) => 2,
        });
        addresses.extend(
            networks
                .into_iter()
                .map(|network| SocketAddr::new(network.ip, local.port())),
        );
        let mut seen = Vec::new();
        addresses.retain(|address| {
            let new = !seen.contains(address);
            seen.push(*address);
            new
        });
        addresses.truncate(wire::MOST_DIRECT_ADDRESSES);
        addresses
    }

    pub(super) async fn reach(
        self: &Arc<Self>,
        host_key: &[u8],
        theirs: &[SocketAddr],
        pipe: Uuid,
    ) -> Option<Lane> {
        let bound = self.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        let candidates = usable(theirs, &(self.networks)(), dual);
        if candidates.is_empty() {
            if let Some(lane) = bound.reach_at(host_key, candidates, pipe).await {
                return Some(lane);
            }
            let stand_in = self.through_relay(pipe, &bound).await?;
            return bound
                .reach_at(host_key, vec![(stand_in, false)], pipe)
                .await;
        }
        let direct_done = Notify::new();
        let direct = async {
            let lane = bound.reach_at(host_key, candidates, pipe).await;
            direct_done.notify_one();
            lane
        };
        let prebind = async {
            tokio::select! {
                () = tokio::time::sleep(RELAY_HEAD_START) => {}
                () = direct_done.notified() => {}
            }
            self.through_relay(pipe, &bound).await
        };
        tokio::pin!(direct, prebind);
        let stand_in = tokio::select! {
            lane = &mut direct => {
                if let Some(lane) = lane {
                    self.release_unused_relay(pipe, &bound);
                    return Some(lane);
                }
                prebind.await?
            }
            stand_in = &mut prebind => {
                if let Some(lane) = direct.await {
                    self.release_unused_relay(pipe, &bound);
                    return Some(lane);
                }
                stand_in?
            }
        };
        bound
            .reach_at(host_key, vec![(stand_in, false)], pipe)
            .await
    }
}

impl Bound {
    async fn reach_at(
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
}

impl Peers {
    async fn bind(self: &Arc<Self>) -> Result<Arc<Bound>> {
        let mut bound = self.bound.lock().await;
        if let Some(bound) = bound.as_ref().filter(|bound| !bound.socket.broken()) {
            return Ok(Arc::clone(bound));
        }
        let socket =
            Demux::new(udp_socket().map_err(|_| Error::Closed)?).map_err(|_| Error::Closed)?;
        let mut config = noq::EndpointConfig::default();
        config.grease_quic_bit(false);
        #[cfg(feature = "host")]
        let server = Some(self.server()?);
        #[cfg(feature = "phone")]
        let server = None;
        let endpoint = noq::Endpoint::new_with_abstract_socket(
            config,
            server,
            Box::new(socket.receiver()),
            Arc::new(TokioRuntime),
        )
        .map_err(|_| Error::Closed)?;
        let client = self.client()?;
        let fresh = Arc::new(Bound {
            endpoint,
            socket,
            client,
            servers: Mutex::new(None),
            reflexive: Mutex::new(None),
            dialed: Locked::new(HashMap::new()),
            dialing: Locked::new(HashMap::new()),
            #[cfg(feature = "host")]
            arrived: Locked::new(HashMap::new()),
        });
        #[cfg(feature = "host")]
        tokio::spawn(accept(
            Arc::downgrade(self),
            Arc::downgrade(&fresh),
            fresh.endpoint.clone(),
        ));
        tokio::spawn(sweep(Arc::downgrade(self), Arc::downgrade(&fresh)));
        *bound = Some(Arc::clone(&fresh));
        drop(bound);
        Ok(fresh)
    }

    pub(crate) fn network_changed(self: &Arc<Self>) {
        if let Ok(mut bound) = self.bound.try_lock() {
            *bound = None;
            drop(bound);
            self.changes.send_modify(|changes| *changes += 1);
            return;
        }
        let peers = Arc::clone(self);
        tokio::spawn(async move {
            peers.forget_bound().await;
            peers.changes.send_modify(|changes| *changes += 1);
        });
    }

    pub(super) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) async fn forget_bound(&self) {
        *self.bound.lock().await = None;
    }

    fn client(&self) -> Result<noq::ClientConfig> {
        let crypto = QuicClientConfig::with_initial(self.keys.direct_client(), initial_suite()?)
            .map_err(|_| invalid("The direct connection settings are not valid."))?;
        let mut client = noq::ClientConfig::new(Arc::new(crypto));
        client.transport_config(transport());
        Ok(client)
    }

    pub(crate) async fn public_ipv4(self: &Arc<Self>) -> Option<Ipv4Addr> {
        let bound = self.bind().await.ok()?;
        let dual = bound.socket.local_addr().ok()?.is_ipv6();
        self.reflexive(&bound, dual)
            .await
            .into_iter()
            .find_map(|address| match address.ip() {
                IpAddr::V4(ip) => Some(ip),
                IpAddr::V6(ip) => ip.to_ipv4_mapped(),
            })
    }

    #[cfg(feature = "host")]
    fn server(&self) -> Result<noq::ServerConfig> {
        let crypto = QuicServerConfig::with_initial(self.keys.direct_server(), initial_suite()?)
            .map_err(|_| invalid("The direct connection settings are not valid."))?;
        let mut server = noq::ServerConfig::with_crypto(Arc::new(crypto));
        server.transport_config(transport());
        Ok(server)
    }

    async fn reflexive(&self, bound: &Bound, dual: bool) -> Vec<SocketAddr> {
        let Some(server) = self.relay.lock().ok().and_then(|relay| relay.clone()) else {
            return Vec::new();
        };
        let mut kept = bound.reflexive.lock().await;
        if let Some(known) = kept.as_ref().filter(|known| known.current(&server)) {
            return known.pair.into_iter().flatten().collect();
        }
        let [ipv4, ipv6] = bound.servers(&server).await;
        let has_global_v6 = dual
            && (self.networks)().iter().any(|network| {
                matches!(
                    network.ip,
                    IpAddr::V6(ip)
                        if !ip.is_unicast_link_local()
                            && !ip.is_unique_local()
                            && !ip.is_loopback()
                )
            });
        let ipv6 = ipv6.filter(|_| has_global_v6);
        let seen4_fut = async {
            match ipv4 {
                Some(server) => bound.socket.stun(server).await,
                None => None,
            }
        };
        let seen6_fut = async {
            match ipv6 {
                Some(server) => bound.socket.stun(server).await,
                None => None,
            }
        };
        tokio::pin!(seen4_fut, seen6_fut);
        let (seen4, seen6) = tokio::select! {
            seen4 = &mut seen4_fut => (seen4, await_second_stun(seen4, seen6_fut).await),
            seen6 = &mut seen6_fut => (await_second_stun(seen6, seen4_fut).await, seen6),
        };
        let pair = [seen4, seen6];
        *kept = Some(Addresses {
            relay: server,
            until: tokio::time::Instant::now() + STUN_KEPT,
            pair,
        });
        pair.into_iter().flatten().collect()
    }
}

impl Bound {
    fn trim(&self) -> bool {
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

async fn await_second_stun(
    first: Option<SocketAddr>,
    second: impl Future<Output = Option<SocketAddr>>,
) -> Option<SocketAddr> {
    if first.is_some() {
        tokio::time::timeout(STUN_GRACE, second)
            .await
            .ok()
            .flatten()
    } else {
        second.await
    }
}

async fn sweep(peers: Weak<Peers>, own: Weak<Bound>) {
    let mut idle_since = None;
    loop {
        tokio::time::sleep(SWEEP).await;
        let Some(peers) = peers.upgrade() else {
            return;
        };
        let mut bound = peers.bound.lock().await;
        let Some(active) = bound
            .as_ref()
            .filter(|active| std::ptr::eq(Arc::as_ptr(active), own.as_ptr()))
        else {
            return;
        };
        let busy = active.trim();
        #[cfg(feature = "host")]
        let busy = busy
            || peers
                .expected
                .lock()
                .is_ok_and(|expected| !expected.is_empty());
        if busy {
            idle_since = None;
        } else if idle_since
            .get_or_insert_with(tokio::time::Instant::now)
            .elapsed()
            >= UNUSED
        {
            *bound = None;
            return;
        }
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

fn identity(connection: &noq::Connection) -> Result<Vec<u8>> {
    let certificates = connection
        .peer_identity()
        .and_then(|identity| identity.downcast::<Vec<CertificateDer<'static>>>().ok());
    device_key(
        certificates
            .as_deref()
            .and_then(|certificates| certificates.first()),
    )
}

fn initial_suite() -> Result<rustls::quic::Suite> {
    cipher_suite::TLS13_AES_128_GCM_SHA256
        .tls13()
        .and_then(rustls::Tls13CipherSuite::quic_suite)
        .ok_or_else(|| invalid("The direct connection settings are not valid."))
}

fn transport() -> Arc<noq::TransportConfig> {
    let mut transport = noq::TransportConfig::default();
    transport.keep_alive_interval(Some(KEEP_ALIVE));
    transport.max_idle_timeout(noq::IdleTimeout::try_from(IDLE).ok());
    transport.max_concurrent_bidi_streams(VarInt::from_u32(MOST_STREAMS));
    transport.max_concurrent_uni_streams(VarInt::from_u32(0));
    transport.congestion_controller_factory(Arc::new(scream::Scream));
    transport.datagram_send_buffer_size(DATAGRAMS_WAITING);
    transport.datagram_receive_buffer_size(Some(DATAGRAMS_ARRIVING));
    let mut acks = noq::AckFrequencyConfig::default();
    acks.ack_eliciting_threshold(VarInt::from_u32(ACK_AFTER))
        .max_ack_delay(Some(ACK_DELAY));
    transport.ack_frequency_config(Some(acks));
    transport.enable_segmentation_offload(false);
    Arc::new(transport)
}
