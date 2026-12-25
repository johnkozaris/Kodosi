//! `SCReAMv2` per draft 03, except that loss without a queue cuts only what parity and resends miss.

use std::{
    any::Any,
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use noq::congestion::{Controller, ControllerFactory, ControllerMetrics};
use noq_proto::RttEstimator;

mod queue;

use queue::Queue;

const MIN_REF_WND: f64 = 3000.0;
const BYTES_IN_FLIGHT_HEAD_ROOM: f64 = 1.5;
const BETA_LOSS: f64 = 0.7;
const BETA_ECN: f64 = 0.8;
const POST_CONGESTION_DELAY_RTTS: f64 = 100.0;
const MUL_INCREASE_FACTOR: f64 = 0.02;
const VIRTUAL_RTT: f64 = 0.025;
const START_RTT_MOST: f64 = 0.2;
const REF_WND_I_UPDATE_MAX_HOLD_RTTS: f64 = 50.0;
const REF_WND_OVERHEAD_MIN: f64 = 1.5;
const REF_WND_OVERHEAD_MAX: f64 = 3.0;
const RATE_PACE_MIN: f64 = 50_000.0;
const PACKET_PACING_HEADROOM: f64 = 1.5;
const MAX_RELAXED_PACING_FACTOR: f64 = 4.0;
const RELAXED_PACING_LIMIT_LOW: f64 = 0.8;
const PACKET_OVERHEAD: f64 = 20.0;
const LOSS_RATE_GAIN: f64 = 0.0025;
const LOSS_TOLERATED: f64 = 0.02;
const ACKED_BITRATE_MARGIN: f64 = 0.8;
const BACKOFF_SCALE_LOW_TARGET_RATE: f64 = 0.25;
const TARGET_BITRATE_MAX: f64 = 100_000_000.0;
const FIRST_PACKETS: f64 = 10.0;
const QUANTUM_PACKETS: u64 = 4;
const SMALLEST_RTT: f64 = 0.001;
const IDLE_RTT_GAIN: f64 = 1.0 / 128.0;

#[derive(Debug, Default)]
pub(crate) struct Scream;

impl ControllerFactory for Scream {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Window::new(now, current_mtu))
    }
}

#[derive(Debug, Default)]
pub(crate) struct Rates {
    carried: AtomicU64,
    pacing: AtomicU64,
}

impl Rates {
    #[cfg(feature = "host")]
    pub(crate) fn carried(&self) -> u64 {
        self.carried.load(Ordering::Relaxed)
    }

    #[cfg(feature = "host")]
    pub(crate) fn pacing(&self) -> u64 {
        self.pacing.load(Ordering::Relaxed)
    }
}

#[cfg(feature = "host")]
pub(crate) fn rates(controller: Box<dyn Controller>) -> Option<Arc<Rates>> {
    controller
        .into_any()
        .downcast::<Window>()
        .ok()
        .map(|window| window.rates)
}

#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    loss: bool,
    ecn: bool,
}

#[derive(Debug, Clone, Copy)]
enum Reaction {
    Overflow,
    PathLoss(f64),
    Ecn,
    Queue(f64),
}

#[derive(Debug, Clone)]
struct Window {
    rates: Arc<Rates>,
    mss: f64,
    ref_wnd: f64,
    ref_wnd_i: f64,
    ref_wnd_i_update_allowed: bool,
    ref_wnd_i_update_time: Option<Instant>,
    ref_wnd_lowest: f64,
    ref_wnd_overhead: f64,
    s_rtt: f64,
    path_rtt: Option<f64>,
    idle: bool,
    queue: Queue,
    loss_rate: f64,
    loss_event_rate: f64,
    seen: Seen,
    congested: bool,
    last_congestion_detected: Option<Instant>,
    last_reaction: Option<Instant>,
    bytes_newly_acked: f64,
    bytes_in_flight: f64,
    bytes_in_flight_prev: f64,
    max_bytes_in_flight: f64,
    max_bytes_in_flight_prev: f64,
    round_at: Instant,
    acked: VecDeque<(Instant, f64)>,
    target_bitrate: f64,
}

impl Window {
    fn new(now: Instant, mtu: u16) -> Self {
        let mss = f64::from(mtu);
        let ref_wnd = (FIRST_PACKETS * mss).max(MIN_REF_WND);
        Self {
            rates: Arc::default(),
            mss,
            ref_wnd,
            ref_wnd_i: 1.0,
            ref_wnd_i_update_allowed: true,
            ref_wnd_i_update_time: None,
            ref_wnd_lowest: ref_wnd,
            ref_wnd_overhead: REF_WND_OVERHEAD_MAX,
            s_rtt: 0.1,
            path_rtt: None,
            idle: false,
            queue: Queue::default(),
            loss_rate: 0.0,
            loss_event_rate: 0.0,
            seen: Seen::default(),
            congested: false,
            last_congestion_detected: None,
            last_reaction: None,
            bytes_newly_acked: 0.0,
            bytes_in_flight: 0.0,
            bytes_in_flight_prev: 0.0,
            max_bytes_in_flight: 0.0,
            max_bytes_in_flight_prev: 0.0,
            round_at: now,
            acked: VecDeque::new(),
            target_bitrate: 0.0,
        }
    }

    fn ref_wnd_ratio(&self) -> f64 {
        (self.mss / self.ref_wnd).min(1.0)
    }

    fn loss_rate_gain(&self) -> f64 {
        LOSS_RATE_GAIN.min(self.mss / self.ref_wnd / 2.0)
    }

    fn trim_acks(&mut self, now: Instant) -> Duration {
        let span = Duration::from_secs_f64((2.0 * self.s_rtt).max(0.04));
        while self
            .acked
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > span)
        {
            self.acked.pop_front();
        }
        span
    }

    fn queue_backoff(&self, backoff: f64, span: Duration) -> f64 {
        let bytes: f64 = self.acked.iter().map(|(_, bytes)| bytes).sum();
        let bitrate = 8.0 * bytes / span.as_secs_f64();
        if self.target_bitrate >= bitrate * ACKED_BITRATE_MARGIN {
            backoff
        } else if self.bytes_in_flight < self.bytes_in_flight_prev {
            0.0
        } else {
            backoff * BACKOFF_SCALE_LOW_TARGET_RATE
        }
    }

    fn react(&mut self, now: Instant) {
        let latency_scale = 1.0 - self.queue.latency_diff_avg;
        let mut scl = ((self.ref_wnd - self.ref_wnd_i) / self.ref_wnd_i * 8.0).powi(2);
        scl = scl.clamp(0.2, 1.0);
        if self.ref_wnd > self.ref_wnd_i && scl < 1.0 {
            scl = (scl * latency_scale).max(0.2);
        }
        let reaction = self.reaction(now);
        if let Some(reaction) = reaction {
            self.note_congestion(now, reaction);
        }
        let span = self.trim_acks(now);
        match reaction {
            Some(Reaction::Overflow) => self.ref_wnd *= BETA_LOSS,
            Some(Reaction::PathLoss(share)) => self.ref_wnd *= 1.0 - share,
            Some(Reaction::Ecn) => self.ref_wnd *= BETA_ECN,
            Some(Reaction::Queue(alpha)) => {
                self.ref_wnd *= 1.0 - self.queue_backoff(alpha / 2.0, span);
            }
            None => {}
        }
        self.ref_wnd = self.ref_wnd.max(MIN_REF_WND);
        if reaction.is_some() {
            self.ref_wnd_lowest = self.ref_wnd;
            self.last_reaction = Some(now);
        } else {
            self.ref_wnd_lowest = self.ref_wnd_lowest.min(self.ref_wnd);
        }
        self.grow(now, scl, latency_scale);
    }

    /// What the last round trip asks for, once in each of them.
    fn reaction(&mut self, now: Instant) -> Option<Reaction> {
        let filling = self.queue.filling();
        if since(self.last_reaction, now) < self.s_rtt {
            return None;
        }
        let Seen { loss, ecn } = std::mem::take(&mut self.seen);
        let loss_beyond = self.loss_rate - LOSS_TOLERATED;
        let reaction = if loss && self.queue.qdelay_avg > self.queue.qdelay_target / 4.0 {
            Some(Reaction::Overflow)
        } else if loss && loss_beyond > 0.0 {
            Some(Reaction::PathLoss(loss_beyond.min(1.0 - BETA_LOSS)))
        } else if ecn {
            Some(Reaction::Ecn)
        } else {
            filling.map(Reaction::Queue)
        };
        let lost = matches!(reaction, Some(Reaction::Overflow | Reaction::PathLoss(_)));
        self.loss_event_rate = 0.99f64.mul_add(self.loss_event_rate, if lost { 0.01 } else { 0.0 });
        reaction
    }

    /// Remembers the window at which the way was full.
    fn note_congestion(&mut self, now: Instant, reaction: Reaction) {
        self.congested = true;
        if !matches!(reaction, Reaction::PathLoss(_)) {
            self.last_congestion_detected = Some(now);
        }
        if self.ref_wnd > (self.ref_wnd_lowest + self.mss).max(self.ref_wnd_lowest * 1.05)
            || since(self.ref_wnd_i_update_time, now) > REF_WND_I_UPDATE_MAX_HOLD_RTTS * self.s_rtt
        {
            self.ref_wnd_i_update_allowed = true;
        }
        if self.ref_wnd_i_update_allowed {
            self.ref_wnd_i = self.ref_wnd;
            self.ref_wnd_i_update_allowed = false;
            self.ref_wnd_i_update_time = Some(now);
        }
    }

    fn grow(&mut self, now: Instant, scl: f64, latency_scale: f64) {
        let post_congestion = (since(self.last_congestion_detected, now)
            / (POST_CONGESTION_DELAY_RTTS * VIRTUAL_RTT.max(self.s_rtt)))
        .clamp(0.0, 1.0)
            * latency_scale;
        let scale_factor = 1.0 + MUL_INCREASE_FACTOR * self.ref_wnd / self.mss;
        let increment_scale = (-3.0f64).mul_add(latency_scale, 4.0);
        let mut increment = self.bytes_newly_acked * self.ref_wnd_ratio() / increment_scale;
        increment *= (self.s_rtt / VIRTUAL_RTT).min(1.0);
        increment *= scl;
        let by_time = if self.last_reaction.is_none() {
            (self.s_rtt.min(START_RTT_MOST) / VIRTUAL_RTT).max(1.0)
        } else {
            1.0
        };
        let multiplier = if scale_factor > 1.0 {
            (scale_factor - 1.0).mul_add(post_congestion * by_time, 1.0)
        } else {
            scale_factor
        };
        increment *= multiplier;
        let allowed = self
            .max_bytes_in_flight
            .max(self.max_bytes_in_flight_prev)
            .mul_add(BYTES_IN_FLIGHT_HEAD_ROOM, self.mss);
        let grown = self.ref_wnd + increment;
        if grown <= allowed && self.target_bitrate < TARGET_BITRATE_MAX {
            self.ref_wnd = grown;
        }
        self.bytes_newly_acked = 0.0;
        self.ref_wnd_overhead = (REF_WND_OVERHEAD_MAX - REF_WND_OVERHEAD_MIN)
            .mul_add(latency_scale, REF_WND_OVERHEAD_MIN);
    }

    fn publish(&mut self) {
        let small_window = 1.0 - (self.ref_wnd_ratio() - 0.1).clamp(0.0, 0.2);
        let packets = self.mss / (self.mss + PACKET_OVERHEAD);
        let carried = small_window * packets * 8.0 * self.ref_wnd / self.s_rtt;
        self.target_bitrate = (carried / 1.2).min(TARGET_BITRATE_MAX);
        let (carried, pacing) = (
            carried.min(TARGET_BITRATE_MAX * 1.2) as u64,
            self.pace_bitrate() as u64,
        );
        self.rates.carried.store(carried, Ordering::Relaxed);
        self.rates.pacing.store(pacing, Ordering::Relaxed);
    }

    fn pace_bitrate(&self) -> f64 {
        let pace = self.target_bitrate.max(RATE_PACE_MIN) * PACKET_PACING_HEADROOM;
        let nominal = self.target_bitrate / TARGET_BITRATE_MAX;
        let relaxed =
            ((nominal - RELAXED_PACING_LIMIT_LOW) / (1.0 - RELAXED_PACING_LIMIT_LOW)).min(1.0);
        let scale = (1.0 - relaxed).clamp(1.0 / MAX_RELAXED_PACING_FACTOR, 1.0);
        pace / scale
    }

    fn acked_packet(&mut self, now: Instant, sent: Instant, bytes: u64, smoothed: Duration) {
        let bytes = bytes as f64;
        let round = now.saturating_duration_since(sent).as_secs_f64();
        let path_rtt = smoothed.as_secs_f64().max(SMALLEST_RTT);
        if self.path_rtt.replace(path_rtt).is_none() {
            self.s_rtt = path_rtt;
        }
        self.queue.sample(now, round);
        let own_time = 8.0 * bytes / self.target_bitrate.max(RATE_PACE_MIN);
        if self.queue.qdelay < self.queue.qdelay_target / 4.0 + own_time {
            self.bytes_newly_acked += bytes;
        }
        if let Some((at, delivered)) = self.acked.back_mut()
            && *at == now
        {
            *delivered += bytes;
        } else {
            self.acked.push_back((now, bytes));
        }
        self.loss_rate *= 1.0 - self.loss_rate_gain();
    }

    fn follow_rtt(&mut self) {
        let Some(path) = self.path_rtt else {
            return;
        };
        let gain = if self.idle && path < self.s_rtt {
            IDLE_RTT_GAIN
        } else {
            1.0
        };
        self.s_rtt = (path - self.s_rtt).mul_add(gain, self.s_rtt);
    }

    fn turn_round(&mut self, now: Instant) {
        if now.saturating_duration_since(self.round_at).as_secs_f64() < self.s_rtt {
            return;
        }
        self.round_at = now;
        self.max_bytes_in_flight_prev = self.max_bytes_in_flight;
        self.max_bytes_in_flight = self.bytes_in_flight;
    }
}

fn since(earlier: Option<Instant>, now: Instant) -> f64 {
    earlier.map_or(f64::MAX, |earlier| {
        now.saturating_duration_since(earlier).as_secs_f64()
    })
}

impl Controller for Window {
    fn on_packet_sent(&mut self, _now: Instant, bytes: u16, _pn: u64) {
        self.bytes_in_flight += f64::from(bytes);
        self.max_bytes_in_flight = self.max_bytes_in_flight.max(self.bytes_in_flight);
    }

    fn on_ack(
        &mut self,
        now: Instant,
        sent: Instant,
        bytes: u64,
        _pn: u64,
        _app_limited: bool,
        rtt: &RttEstimator,
    ) {
        self.acked_packet(now, sent, bytes, rtt.get());
    }

    fn on_end_acks(
        &mut self,
        now: Instant,
        in_flight: u64,
        app_limited: bool,
        _largest_packet_num_acked: Option<u64>,
    ) {
        self.idle = app_limited;
        self.follow_rtt();
        self.bytes_in_flight_prev = self.bytes_in_flight;
        let in_flight = in_flight as f64;
        self.bytes_in_flight = in_flight;
        self.queue.average(now, self.s_rtt, self.congested);
        self.queue.adjust_target(now, self.loss_event_rate);
        self.react(now);
        self.publish();
        self.turn_round(now);
    }

    fn on_congestion_event(
        &mut self,
        _now: Instant,
        _sent: Instant,
        is_persistent_congestion: bool,
        is_ecn: bool,
        _lost_bytes: u64,
        _largest_lost_pn: u64,
    ) {
        if is_ecn {
            self.seen.ecn = true;
        } else {
            self.seen.loss = true;
        }
        if is_persistent_congestion {
            self.ref_wnd = MIN_REF_WND;
            self.publish();
        }
    }

    fn on_packet_lost(&mut self, lost_bytes: u16, _pn: u64, _now: Instant) {
        let gain = self.loss_rate_gain();
        self.loss_rate = (1.0 - gain).mul_add(self.loss_rate, gain);
        self.bytes_in_flight = (self.bytes_in_flight - f64::from(lost_bytes)).max(0.0);
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.mss = f64::from(new_mtu);
    }

    fn window(&self) -> u64 {
        (self.ref_wnd * self.ref_wnd_overhead).max(2.0 * self.mss) as u64
    }

    fn metrics(&self) -> ControllerMetrics {
        let (pacing, bandwidth, mss) = (
            (self.pace_bitrate() / 8.0) as u64,
            self.target_bitrate as u64,
            self.mss as u64,
        );
        let mut metrics = ControllerMetrics::default();
        metrics.congestion_window = self.window();
        metrics.pacing_rate = Some(pacing);
        metrics.bandwidth_estimate = Some(bandwidth);
        metrics.send_quantum = Some(QUANTUM_PACKETS * mss);
        metrics
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(self.clone())
    }

    fn initial_window(&self) -> u64 {
        ((FIRST_PACKETS * self.mss).max(MIN_REF_WND) * REF_WND_OVERHEAD_MAX) as u64
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}
