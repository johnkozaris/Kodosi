//! A stream on a direct connection, and the datagrams beside it.

use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex as Locked, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use noq::VarInt;
use stream::media;
use tokio::sync::mpsc;
use uuid::Uuid;

use super::{ARRIVAL, REFUSED, TAKEN, relay};
use crate::network::{Error, Result};

#[cfg(feature = "host")]
use super::DATAGRAMS_WAITING;
#[cfg(feature = "host")]
use crate::network::terminal_connections::scream;
#[cfg(feature = "host")]
use std::sync::atomic::AtomicU16;
#[cfg(test)]
use tokio_util::sync::CancellationToken;

const FIRST_RTT: Duration = Duration::from_millis(50);
const LEAST_DATAGRAM: usize = 1162;
const FLOW_SHARDS: usize = 4096;
#[cfg(feature = "host")]
const FLOW_REPORTS: usize = 64;
const LANE_MESSAGE: usize = 1024 * 1024;
const LANE_QUEUE: usize = 32;

pub(super) struct Joined {
    pub(super) connection: noq::Connection,
    pub(super) stand_in: Option<SocketAddr>,
    uses: AtomicUsize,
    unused_since: Locked<tokio::time::Instant>,
    flows: Locked<HashMap<(u8, u16), mpsc::Sender<Bytes>>>,
    sorting: Locked<Option<tokio::task::AbortHandle>>,
    #[cfg(feature = "host")]
    next_flow: AtomicU16,
    #[cfg(feature = "host")]
    rates: Locked<Option<Arc<scream::Rates>>>,
}

impl Joined {
    pub(super) fn new(connection: noq::Connection, address: SocketAddr) -> Arc<Self> {
        let joined = Arc::new(Self {
            connection: connection.clone(),
            stand_in: relay::is_stand_in(address).then_some(address),
            uses: AtomicUsize::new(0),
            unused_since: Locked::new(tokio::time::Instant::now()),
            flows: Locked::new(HashMap::new()),
            sorting: Locked::new(None),
            #[cfg(feature = "host")]
            next_flow: AtomicU16::new(0),
            #[cfg(feature = "host")]
            rates: Locked::new(None),
        });
        let sorting = tokio::spawn(sort_datagrams(Arc::downgrade(&joined), connection));
        if let Ok(mut kept) = joined.sorting.lock() {
            *kept = Some(sorting.abort_handle());
        }
        joined
    }

    pub(super) fn open(&self) -> bool {
        self.connection.close_reason().is_none()
    }

    pub(super) fn unused_for(&self, now: tokio::time::Instant) -> Duration {
        if self.uses.load(Ordering::Acquire) > 0 {
            return Duration::ZERO;
        }
        self.unused_since.lock().map_or(Duration::ZERO, |since| {
            now.saturating_duration_since(*since)
        })
    }
}

async fn sort_datagrams(joined: Weak<Joined>, connection: noq::Connection) {
    while let Ok(datagram) = connection.read_datagram().await {
        let Some(joined) = joined.upgrade() else {
            return;
        };
        let Some(route) = media::route(&datagram) else {
            continue;
        };
        let Ok(mut flows) = joined.flows.lock() else {
            return;
        };
        let gone = flows.get(&route).is_some_and(|flow| {
            matches!(
                flow.try_send(datagram),
                Err(mpsc::error::TrySendError::Closed(_))
            )
        });
        if gone {
            flows.remove(&route);
        }
    }
}

#[derive(Clone)]
pub(in super::super) struct Media(Arc<Joined>);

impl Media {
    #[cfg(feature = "host")]
    pub(in super::super) fn host(&self) -> Option<(u16, mpsc::Receiver<Bytes>)> {
        let (sender, reports) = mpsc::channel(FLOW_REPORTS);
        let flow = {
            let mut flows = self.0.flows.lock().ok()?;
            flows.retain(|_, flow| !flow.is_closed());
            let flow = (0..=u16::MAX)
                .map(|_| self.0.next_flow.fetch_add(1, Ordering::Relaxed))
                .find(|flow| !flows.contains_key(&(media::REPORT, *flow)))?;
            flows.insert((media::REPORT, flow), sender);
            flow
        };
        Some((flow, reports))
    }

    pub(in super::super) fn view(&self, flow: u16) -> Option<mpsc::Receiver<Bytes>> {
        let (sender, shards) = mpsc::channel(FLOW_SHARDS);
        let mut flows = self.0.flows.lock().ok()?;
        flows.retain(|_, flow| !flow.is_closed());
        if flows.contains_key(&(media::SHARD, flow)) || flows.contains_key(&(media::SOUND, flow)) {
            return None;
        }
        flows.insert((media::SOUND, flow), sender.clone());
        flows.insert((media::SHARD, flow), sender);
        Some(shards)
    }

    #[cfg(feature = "host")]
    pub(in super::super) fn hosted(&self) -> usize {
        self.0.flows.lock().map_or(1, |flows| {
            flows
                .iter()
                .filter(|((kind, _), flow)| *kind == media::REPORT && !flow.is_closed())
                .count()
        })
    }

    #[cfg(feature = "host")]
    pub(in super::super) async fn send_when_room(&self, datagram: Bytes) -> bool {
        match self.0.connection.send_datagram_wait(datagram).await {
            Ok(()) | Err(noq::SendDatagramError::TooLarge) => true,
            Err(_) => false,
        }
    }

    pub(in super::super) fn report(&self, report: Bytes) {
        drop(self.0.connection.send_datagram(report));
    }

    pub(in super::super) fn datagram_bytes(&self) -> usize {
        self.0
            .connection
            .max_datagram_size()
            .unwrap_or(LEAST_DATAGRAM)
    }

    pub(in super::super) fn rtt(&self) -> Duration {
        self.0
            .connection
            .rtt(noq::PathId::ZERO)
            .unwrap_or(FIRST_RTT)
    }

    #[cfg(feature = "host")]
    pub(in super::super) fn carried(&self) -> Option<u64> {
        self.rates().map(|rates| rates.carried())
    }

    #[cfg(feature = "host")]
    pub(in super::super) fn link(&self) -> media::Link {
        let hosted = u64::try_from(self.hosted().max(1)).unwrap_or(1);
        media::Link {
            rtt: self.rtt(),
            pacing: self.rates().map_or(0, |rates| rates.pacing()) / hosted,
            ahead: DATAGRAMS_WAITING.saturating_sub(self.0.connection.datagram_send_buffer_space()),
        }
    }

    #[cfg(feature = "host")]
    fn rates(&self) -> Option<Arc<scream::Rates>> {
        let mut kept = self.0.rates.lock().ok()?;
        if kept.is_none() {
            *kept = scream::rates(self.0.connection.congestion_state(noq::PathId::ZERO)?);
        }
        kept.as_ref().map(Arc::clone)
    }

    pub(in super::super) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Drop for Joined {
    fn drop(&mut self) {
        if let Some(sorting) = self.sorting.get_mut().ok().and_then(Option::take) {
            sorting.abort();
        }
    }
}

pub(super) struct Use(Arc<Joined>);

impl Use {
    pub(super) fn new(joined: &Arc<Joined>) -> Self {
        joined.uses.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(joined))
    }
}

impl Drop for Use {
    fn drop(&mut self) {
        if self.0.uses.fetch_sub(1, Ordering::AcqRel) == 1
            && let Ok(mut since) = self.0.unused_since.lock()
        {
            *since = tokio::time::Instant::now();
        }
    }
}

pub(in super::super) struct Lane {
    writer: Writer,
    pub(super) reader: mpsc::Receiver<Vec<u8>>,
    writing: Option<Write>,
    used: Option<Use>,
}

pub(in super::super) enum LaneEvent {
    Received(Vec<u8>),
    Sent,
    Lost,
}

enum Writer {
    Quic(noq::SendStream),
    #[cfg(test)]
    Memory(mpsc::Sender<Vec<u8>>, CancellationToken),
}

struct Write {
    since: tokio::time::Instant,
    parts: [Bytes; 2],
    first: usize,
}

impl Write {
    async fn flush(&mut self, writer: &mut Writer) -> Result<()> {
        match writer {
            Writer::Quic(send) => {
                // Each individual write is cancel-safe. Keep both the partial
                // chunk and the cursor on the lane across route events.
                let count = self.parts.len();
                let mut rest = &mut self.parts[self.first..];
                while !rest.is_empty() {
                    send.write_many_chunks(&mut rest)
                        .await
                        .map_err(|_| Error::Closed)?;
                    self.first = count - rest.len();
                }
            }
            #[cfg(test)]
            Writer::Memory(sender, _) => {
                let permit = sender.reserve().await.map_err(|_| Error::Closed)?;
                permit.send([&self.parts[0][4..], &self.parts[1]].concat());
            }
        }
        Ok(())
    }
}

pub(super) enum OpenLane {
    Opened(Lane),
    Refused,
    Broken,
}

impl Lane {
    pub(super) fn quic(send: noq::SendStream, receive: noq::RecvStream, used: Use) -> Self {
        let (messages, reader) = mpsc::channel(LANE_QUEUE);
        tokio::spawn(read_lane(receive, messages));
        Self {
            writer: Writer::Quic(send),
            reader,
            writing: None,
            used: Some(used),
        }
    }

    pub(in super::super) fn queue(&mut self, prefix: &[u8], payload: Bytes) -> Result<()> {
        if self.writing.is_some() {
            return Err(Error::Closed);
        }
        let length = u32::try_from(prefix.len() + payload.len()).map_err(|_| Error::Closed)?;
        let mut header = Vec::with_capacity(4 + prefix.len());
        header.extend_from_slice(&length.to_be_bytes());
        header.extend_from_slice(prefix);
        self.writing = Some(Write {
            since: tokio::time::Instant::now(),
            parts: [header.into(), payload],
            first: 0,
        });
        Ok(())
    }

    pub(in super::super) fn writing_since(&self) -> Option<tokio::time::Instant> {
        self.writing.as_ref().map(|write| write.since)
    }

    pub(in super::super) async fn next(&mut self) -> LaneEvent {
        let received = if let Some(write) = &mut self.writing {
            tokio::select! {
                biased;
                result = write.flush(&mut self.writer) => {
                    if result.is_err() {
                        return LaneEvent::Lost;
                    }
                    self.writing = None;
                    return LaneEvent::Sent;
                }
                message = self.reader.recv() => message,
            }
        } else {
            self.reader.recv().await
        };
        received.map_or(LaneEvent::Lost, LaneEvent::Received)
    }

    pub(in super::super) fn media(&self) -> Option<Media> {
        self.used.as_ref().map(|used| Media(Arc::clone(&used.0)))
    }

    pub(in super::super) fn forwarded(&self) -> bool {
        self.used
            .as_ref()
            .is_some_and(|used| used.0.stand_in.is_some())
    }

    pub(in super::super) fn abandon(mut self) {
        self.reset();
    }

    fn reset(&mut self) {
        self.writing = None;
        match &mut self.writer {
            Writer::Quic(send) => {
                drop(send.reset(VarInt::from_u32(0)));
                if let Some(used) = &self.used
                    && used.0.uses.load(Ordering::Acquire) <= 1
                {
                    used.0.connection.close(VarInt::from_u32(0), b"");
                }
            }
            #[cfg(test)]
            Writer::Memory(_, wire) => wire.cancel(),
        }
    }

    #[cfg(test)]
    pub(in super::super) fn memory(
        writer: mpsc::Sender<Vec<u8>>,
        reader: mpsc::Receiver<Vec<u8>>,
        wire: CancellationToken,
    ) -> Self {
        Self {
            writer: Writer::Memory(writer, wire),
            reader,
            writing: None,
            used: None,
        }
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        // Dropping a QUIC stream normally finishes it, even if only the
        // length prefix made it to the peer.
        if self.writing.is_some() {
            self.reset();
        }
    }
}

pub(super) async fn open_lane(joined: &Arc<Joined>, pipe: Uuid) -> OpenLane {
    let used = Use::new(joined);
    let opened = async {
        let (mut send, mut receive) = joined
            .connection
            .open_bi()
            .await
            .map_err(|_| OpenLane::Broken)?;
        send.write_all(pipe.as_bytes())
            .await
            .map_err(|_| OpenLane::Broken)?;
        let mut taken = [0];
        receive
            .read_exact(&mut taken)
            .await
            .map_err(|_| OpenLane::Broken)?;
        match taken[0] {
            TAKEN => Ok((send, receive)),
            REFUSED => Err(OpenLane::Refused),
            _ => Err(OpenLane::Broken),
        }
    };
    match tokio::time::timeout(ARRIVAL, opened).await {
        Ok(Ok((send, receive))) => OpenLane::Opened(Lane::quic(send, receive, used)),
        Ok(Err(outcome)) => outcome,
        Err(_) => OpenLane::Broken,
    }
}

async fn read_lane(mut receive: noq::RecvStream, messages: mpsc::Sender<Vec<u8>>) {
    loop {
        let Ok(permit) = messages.reserve().await else {
            drop(receive.stop(VarInt::from_u32(0)));
            return;
        };
        let message = tokio::select! {
            () = messages.closed() => {
                drop(receive.stop(VarInt::from_u32(0)));
                return;
            }
            message = read_message(&mut receive) => message,
        };
        let Some(message) = message else {
            return;
        };
        permit.send(message);
    }
}

async fn read_message(receive: &mut noq::RecvStream) -> Option<Vec<u8>> {
    let mut length = [0; 4];
    receive.read_exact(&mut length).await.ok()?;
    let length = usize::try_from(u32::from_be_bytes(length)).ok()?;
    if length > LANE_MESSAGE {
        return None;
    }
    let mut message = vec![0; length];
    receive.read_exact(&mut message).await.ok()?;
    Some(message)
}
