//! The one UDP socket of the direct connections, which also carries the relay and STUN.

use std::{
    collections::{HashMap, VecDeque},
    fmt, io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    num::NonZeroUsize,
    pin::Pin,
    sync::{
        Arc, Mutex as Locked,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    task::{Context, Poll, ready},
};

use noq::{
    AsyncUdpSocket, UdpSender,
    udp::{RecvMeta, Transmit, UdpSocketState},
};
use tokio::{
    io::Interest,
    sync::{Notify, oneshot},
};

use super::{
    STUN_WAIT,
    networks::{is_lan, own_networks},
    relay,
};

const STUN_COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const MOST_RESETS: u32 = 64;
const PORTS: std::ops::RangeInclusive<u16> = 47360..=47379;

pub(super) fn udp_socket() -> io::Result<std::net::UdpSocket> {
    let ports = || PORTS.chain([0]);
    let socket = ports()
        .find_map(|port| dual_stack(port).ok())
        .map(std::net::UdpSocket::from)
        .or_else(|| {
            ports().find_map(|port| std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)).ok())
        })
        .ok_or_else(|| io::Error::from(io::ErrorKind::AddrNotAvailable))?;
    socket.set_nonblocking(true)?;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    if let Err(error) = kodosi_os::network::carry_as_screen_sharing(&socket) {
        tracing::warn!(%error, "the direct connection socket keeps the default traffic class");
    }
    Ok(socket)
}

fn dual_stack(port: u16) -> io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(
        socket2::Domain::IPV6,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    socket.set_only_v6(false)?;
    socket.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
    Ok(socket)
}

struct StunRequest<'a> {
    socket: &'a Demux,
    id: [u8; 12],
}

impl Drop for StunRequest<'_> {
    fn drop(&mut self) {
        if let Ok(mut asked) = self.socket.asked.lock() {
            asked.remove(&self.id);
        }
    }
}

#[derive(Debug)]
pub(super) struct Demux {
    io: tokio::net::UdpSocket,
    state: UdpSocketState,
    pub(super) dual: bool,
    asked: Locked<HashMap<[u8; 12], oneshot::Sender<SocketAddr>>>,
    pub(super) relays: Locked<relay::Routes>,
    pub(super) bound_notify: Notify,
    broken: AtomicBool,
    resets: AtomicU32,
    send_error_told: AtomicBool,
}

impl Demux {
    pub(super) fn new(socket: std::net::UdpSocket) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            dual: socket.local_addr()?.is_ipv6(),
            state: UdpSocketState::new((&socket).into())?,
            io: tokio::net::UdpSocket::from_std(socket)?,
            asked: Locked::new(HashMap::new()),
            relays: Locked::new(relay::Routes::default()),
            bound_notify: Notify::new(),
            broken: AtomicBool::new(false),
            resets: AtomicU32::new(0),
            send_error_told: AtomicBool::new(false),
        }))
    }

    pub(super) fn receiver(self: &Arc<Self>) -> Receiver {
        Receiver {
            socket: Arc::clone(self),
            pending: VecDeque::new(),
        }
    }

    pub(super) fn local_addr(&self) -> io::Result<SocketAddr> {
        self.io.local_addr()
    }

    pub(super) fn broken(&self) -> bool {
        self.broken.load(Ordering::Acquire)
    }

    /// The address in the form that this socket takes.
    fn addressed(&self, to: SocketAddr) -> SocketAddr {
        match to {
            SocketAddr::V4(to) if self.dual => {
                SocketAddr::new(IpAddr::V6(to.ip().to_ipv6_mapped()), to.port())
            }
            to => to,
        }
    }

    pub(super) fn send_to(&self, destination: SocketAddr, contents: &[u8]) -> io::Result<()> {
        self.try_send(&Transmit {
            destination: self.addressed(destination),
            ecn: None,
            contents,
            segment_size: None,
            src_ip: None,
        })
    }

    pub(super) async fn stun(&self, server: SocketAddr) -> Option<SocketAddr> {
        for _ in 0..2 {
            let mut id = [0; 12];
            aws_lc_rs::rand::fill(&mut id).ok()?;
            let (sender, answer) = oneshot::channel();
            self.asked.lock().ok()?.insert(id, sender);
            let pending = StunRequest { socket: self, id };
            if let Err(error) = self.send_to(server, &stun_request(id)) {
                drop(pending);
                if error.kind() == io::ErrorKind::WouldBlock {
                    if tokio::time::timeout(STUN_WAIT, self.io.writable())
                        .await
                        .is_err()
                    {
                        return None;
                    }
                    continue;
                }
                if matches!(
                    error.kind(),
                    io::ErrorKind::NetworkUnreachable
                        | io::ErrorKind::HostUnreachable
                        | io::ErrorKind::AddrNotAvailable
                ) {
                    return None;
                }
                continue;
            }
            let answered = tokio::time::timeout(STUN_WAIT, answer).await;
            if let Ok(Ok(address)) = answered {
                return Some(address);
            }
        }
        None
    }

    fn relayed(&self, packet: &mut [u8], details: &mut RecvMeta) -> Option<usize> {
        let (handed, consumed, newly_bound) =
            self.relays
                .lock()
                .ok()?
                .unwrap(packet, details.addr, details.stride);
        if newly_bound {
            self.bound_notify.notify_waiters();
        }
        let (stand_in, length, stride) = handed?;
        details.addr = stand_in;
        details.len = length;
        details.stride = stride;
        details.ecn = None;
        Some(consumed)
    }

    fn accept_stun(&self, datagram: &[u8]) {
        if let Some((id, address)) = stun_answer(datagram)
            && let Some(asked) = self
                .asked
                .lock()
                .ok()
                .and_then(|mut asked| asked.remove(&id))
        {
            let _sent = asked.send(address);
        }
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        let sent = self.send_as_routed(transmit);
        if let Err(error) = &sent
            && matches!(
                error.kind(),
                io::ErrorKind::HostUnreachable | io::ErrorKind::PermissionDenied
            )
            && !self.send_error_told.swap(true, Ordering::Relaxed)
        {
            if cfg!(target_os = "macos")
                && !relay::is_stand_in(transmit.destination)
                && is_lan(transmit.destination.ip(), &own_networks())
            {
                tracing::warn!(%error, "local packet send failed; check the route and macOS Local Network access");
            } else {
                tracing::warn!(%error, "packet send failed");
            }
        }
        sent
    }

    fn send_as_routed(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        let send = |transmit: &Transmit<'_>| {
            self.io.try_io(Interest::WRITABLE, || {
                self.state.try_send((&self.io).into(), transmit)
            })
        };
        if !relay::is_stand_in(transmit.destination) {
            return send(transmit);
        }
        let Some((server, header)) = self
            .relays
            .lock()
            .ok()
            .and_then(|routes| routes.wrap(transmit.destination))
        else {
            return Ok(());
        };
        let packet = relay::wrapped(header, transmit.contents, transmit.segment_size);
        send(&Transmit {
            destination: self.addressed(server),
            ecn: None,
            contents: &packet,
            segment_size: relay::wrapped_segment(transmit.segment_size),
            src_ip: None,
        })
    }
}

#[derive(Debug)]
pub(super) struct Receiver {
    socket: Arc<Demux>,
    pending: VecDeque<(RecvMeta, Vec<u8>)>,
}

impl Receiver {
    fn forward(&mut self, bufs: &mut [io::IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut kept = 0;
        for i in 0..meta.len() {
            let original = meta[i];
            let packet = &mut bufs[i][..original.len];
            let mut consumed = original.len;
            if matches!(packet.first(), Some(&(relay::DATA | relay::BOUND))) {
                let Some(end) = self.socket.relayed(packet, &mut meta[i]) else {
                    continue;
                };
                consumed = end;
            } else if original.len == original.stride
                && packet.first().is_none_or(|first| first & 0x40 == 0)
            {
                // STUN responses lack the QUIC fixed bit. Bit greasing is disabled.
                self.socket.accept_stun(packet);
                continue;
            }
            let queued = !self.pending.is_empty();
            if queued {
                self.pending
                    .push_back((meta[i], packet[..meta[i].len].to_vec()));
            }
            while consumed < original.len {
                let tail = &mut packet[consumed..];
                let mut details = original;
                let Some(end) = self.socket.relayed(tail, &mut details) else {
                    break;
                };
                self.pending
                    .push_back((details, tail[..details.len].to_vec()));
                consumed += end;
            }
            if !queued {
                if kept != i {
                    bufs.swap(kept, i);
                    meta.swap(kept, i);
                }
                kept += 1;
            }
        }
        kept
    }

    fn drain(&mut self, bufs: &mut [io::IoSliceMut<'_>], meta: &mut [RecvMeta]) -> usize {
        let mut count = 0;
        while count < bufs.len() {
            let Some((details, packet)) = self.pending.pop_front() else {
                break;
            };
            if let Some(dest) = bufs[count].get_mut(..details.len) {
                dest.copy_from_slice(&packet);
                meta[count] = details;
                count += 1;
            }
        }
        count
    }
}

impl AsyncUdpSocket for Receiver {
    fn create_sender(&self) -> Pin<Box<dyn UdpSender>> {
        Box::pin(Sender {
            socket: Arc::clone(&self.socket),
            writable: None,
        })
    }

    fn poll_recv(
        &mut self,
        cx: &mut Context<'_>,
        bufs: &mut [io::IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        let limit = bufs.len().min(meta.len());
        if limit == 0 {
            return Poll::Ready(Ok(0));
        }
        let bufs = &mut bufs[..limit];
        let meta = &mut meta[..limit];
        if !self.pending.is_empty() {
            let count = self.drain(bufs, meta);
            if count > 0 {
                return Poll::Ready(Ok(count));
            }
        }
        loop {
            let shared = &self.socket;
            ready!(shared.io.poll_recv_ready(cx))?;
            let read = shared.io.try_io(Interest::READABLE, || {
                shared.state.recv((&shared.io).into(), bufs, meta)
            });
            match read {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Ok(0) => return Poll::Ready(Ok(0)),
                Ok(count) => {
                    shared.resets.store(0, Ordering::Relaxed);
                    let kept = self.forward(&mut bufs[..count], &mut meta[..count]);
                    if kept > 0 {
                        let extra = self.drain(&mut bufs[kept..], &mut meta[kept..]);
                        return Poll::Ready(Ok(kept + extra));
                    }
                }
                // noq retries at once on ConnectionReset and closes the endpoint on other errors.
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {
                    if shared.resets.fetch_add(1, Ordering::Relaxed) < MOST_RESETS {
                        return Poll::Ready(Err(error));
                    }
                    shared.broken.store(true, Ordering::Release);
                    return Poll::Ready(Err(io::Error::new(io::ErrorKind::NotConnected, error)));
                }
                Err(error) => {
                    shared.broken.store(true, Ordering::Release);
                    return Poll::Ready(Err(error));
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    fn max_receive_segments(&self) -> NonZeroUsize {
        self.socket.state.gro_segments()
    }

    fn may_fragment(&self) -> bool {
        self.socket.state.may_fragment()
    }
}

/// Tokio wakes only the last task that polled a socket's readiness directly.
struct Sender {
    socket: Arc<Demux>,
    writable: Option<Pin<Box<dyn Future<Output = io::Result<()>> + Send + Sync>>>,
}

impl fmt::Debug for Sender {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Sender").finish_non_exhaustive()
    }
}

impl UdpSender for Sender {
    fn poll_send(
        mut self: Pin<&mut Self>,
        transmit: &Transmit<'_>,
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if let Some(writable) = this.writable.as_mut() {
                let ready = ready!(writable.as_mut().poll(cx));
                this.writable = None;
                ready?;
            }
            match this.socket.try_send(transmit) {
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    let shared = Arc::clone(&this.socket);
                    this.writable = Some(Box::pin(async move { shared.io.writable().await }));
                }
                Err(_) | Ok(()) => return Poll::Ready(Ok(())),
            }
        }
    }

    fn max_transmit_segments(&self) -> NonZeroUsize {
        self.socket.state.max_gso_segments()
    }
}

fn stun_request(id: [u8; 12]) -> [u8; 20] {
    let mut request = [0; 20];
    request[1] = 0x01;
    request[4..8].copy_from_slice(&STUN_COOKIE);
    request[8..].copy_from_slice(&id);
    request
}

fn stun_answer(datagram: &[u8]) -> Option<([u8; 12], SocketAddr)> {
    if datagram.get(..2)? != [0x01, 0x01] || datagram.get(4..8)? != STUN_COOKIE {
        return None;
    }
    let id: [u8; 12] = datagram.get(8..20)?.try_into().ok()?;
    let length = usize::from(u16::from_be_bytes(datagram.get(2..4)?.try_into().ok()?));
    let mut attributes = datagram.get(20..20 + length)?;
    while attributes.len() >= 4 {
        let kind = u16::from_be_bytes([attributes[0], attributes[1]]);
        let size = usize::from(u16::from_be_bytes([attributes[2], attributes[3]]));
        let value = attributes.get(4..4 + size)?;
        if kind == 0x0020 && size >= 8 {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let ip = match (value[1], size) {
                (0x01, 8) => {
                    let mut octets: [u8; 4] = value[4..8].try_into().ok()?;
                    for (octet, key) in octets.iter_mut().zip(STUN_COOKIE) {
                        *octet ^= key;
                    }
                    IpAddr::V4(Ipv4Addr::from(octets))
                }
                (0x02, 20) => {
                    let mut octets: [u8; 16] = value[4..20].try_into().ok()?;
                    for (octet, key) in octets.iter_mut().zip(STUN_COOKIE.iter().chain(&id)) {
                        *octet ^= key;
                    }
                    IpAddr::V6(Ipv6Addr::from(octets))
                }
                _ => return None,
            };
            return Some((id, SocketAddr::new(ip, port)));
        }
        attributes = attributes
            .get(4 + size.next_multiple_of(4)..)
            .unwrap_or_default();
    }
    None
}
