//! How long packets wait in the queues on their way, and how long they may.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use super::{VIRTUAL_RTT, since};

const QDELAY_TARGET_LO: f64 = 0.03;
const QDELAY_TARGET_HI: f64 = 0.4;
const QDELAY_AVG_G: f64 = 1.0 / 4.0;
const QDELAY_SHORT_AVG_G: f64 = 1.0 / 5.0;
const QDELAY_LONG_AVG_G: f64 = 1.0 / 50.0;
const LATENCY_DIFF_MARGIN_1: f64 = 0.001;
const LATENCY_DIFF_MARGIN_2: f64 = 0.01;
const LATENCY_DIFF_UP_GAIN: f64 = 20.0;
const LATENCY_DIFF_DOWN_GAIN: f64 = 2.0;
const BASE_SPAN: Duration = Duration::from_secs(10);
const BASE_SPANS: usize = 3;
const NORM_EVERY: Duration = Duration::from_millis(50);
const NORM_KEPT: usize = 200;
const NORM_AVERAGED: usize = 50;

#[derive(Debug, Clone)]
pub(super) struct Queue {
    /// The shortest round trip in each of the last spans, which is a way without a queue.
    base: VecDeque<(Instant, f64)>,
    pub(super) qdelay: f64,
    pub(super) qdelay_avg: f64,
    qdelay_avg_prev: f64,
    qdelay_avg_at: Option<Instant>,
    pub(super) qdelay_target: f64,
    qdelay_short_avg: f64,
    qdelay_long_avg: f64,
    pub(super) latency_diff_avg: f64,
    norms: VecDeque<f64>,
    norm_at: Option<Instant>,
}

impl Default for Queue {
    fn default() -> Self {
        Self {
            base: VecDeque::new(),
            qdelay: 0.0,
            qdelay_avg: 0.0,
            qdelay_avg_prev: 0.0,
            qdelay_avg_at: None,
            qdelay_target: QDELAY_TARGET_LO,
            qdelay_short_avg: 0.0,
            qdelay_long_avg: 0.0,
            latency_diff_avg: 0.0,
            norms: VecDeque::new(),
            norm_at: None,
        }
    }
}

impl Queue {
    /// Takes the round trip of a packet.
    pub(super) fn sample(&mut self, now: Instant, round: f64) {
        match self.base.back_mut() {
            Some((started, least)) if now.saturating_duration_since(*started) < BASE_SPAN => {
                *least = least.min(round);
            }
            _ => {
                self.base.push_back((now, round));
                if self.base.len() > BASE_SPANS {
                    self.base.pop_front();
                }
            }
        }
        let base = self.base.iter().map(|(_, least)| *least);
        self.qdelay = (round - base.fold(round, f64::min)).max(0.0);
    }

    /// How far packets wait beyond half of the target, from 0 to 1, while they do not wait less than at
    /// the last call.
    pub(super) fn filling(&mut self) -> Option<f64> {
        let before = std::mem::replace(&mut self.qdelay_avg_prev, self.qdelay_avg);
        let half = self.qdelay_target / 2.0;
        (self.qdelay_avg > half && self.qdelay_avg >= before)
            .then(|| ((self.qdelay_avg - half) / half).clamp(0.0, 1.0))
    }

    pub(super) fn average(&mut self, now: Instant, s_rtt: f64, congested: bool) {
        if since(self.qdelay_avg_at, now) < VIRTUAL_RTT.min(s_rtt) {
            return;
        }
        self.qdelay_avg = if self.qdelay < self.qdelay_avg {
            self.qdelay
        } else {
            QDELAY_AVG_G.mul_add(self.qdelay, (1.0 - QDELAY_AVG_G) * self.qdelay_avg)
        };
        self.average_latency_diff(congested);
        self.qdelay_avg_at = Some(now);
    }

    fn average_latency_diff(&mut self, congested: bool) {
        self.qdelay_short_avg = self.qdelay.mul_add(
            QDELAY_SHORT_AVG_G,
            self.qdelay_short_avg * (1.0 - QDELAY_SHORT_AVG_G),
        );
        self.qdelay_long_avg = self.qdelay.mul_add(
            QDELAY_LONG_AVG_G,
            self.qdelay_long_avg * (1.0 - QDELAY_LONG_AVG_G),
        );
        if !congested {
            self.qdelay_long_avg = self.qdelay_short_avg;
            return;
        }
        let diff = (self.qdelay_short_avg - self.qdelay_long_avg - LATENCY_DIFF_MARGIN_1)
            .clamp(-LATENCY_DIFF_MARGIN_1, LATENCY_DIFF_MARGIN_1);
        let gain = if diff > 0.0 {
            let low = (self.qdelay_avg / LATENCY_DIFF_MARGIN_2).min(1.0);
            (LATENCY_DIFF_UP_GAIN * diff).mul_add(low, self.latency_diff_avg)
        } else {
            LATENCY_DIFF_DOWN_GAIN.mul_add(diff, self.latency_diff_avg)
        };
        self.latency_diff_avg = gain.clamp(0.0, 1.0);
    }

    pub(super) fn adjust_target(&mut self, now: Instant, loss_event_rate: f64) {
        if since(self.norm_at, now) < NORM_EVERY.as_secs_f64() {
            return;
        }
        self.norm_at = Some(now);
        self.norms.push_back(self.qdelay / QDELAY_TARGET_LO);
        if self.norms.len() > NORM_KEPT {
            self.norms.pop_front();
        }
        let count = self.norms.len() as f64;
        let mean = self.norms.iter().sum::<f64>() / count;
        let squares = self.norms.iter().map(|norm| (norm - mean).powi(2));
        let variance = squares.sum::<f64>() / count;
        let recent = self.norms.iter().rev().take(NORM_AVERAGED);
        let average = recent.sum::<f64>() / self.norms.len().min(NORM_AVERAGED) as f64;
        let new_target = (average + variance.sqrt()) * QDELAY_TARGET_LO;
        let target = if loss_event_rate > 0.002 {
            1.5 * new_target
        } else if variance < 0.2 {
            new_target
        } else if new_target < QDELAY_TARGET_LO {
            (self.qdelay_target * 0.5).max(new_target)
        } else {
            self.qdelay_target * 0.9
        };
        self.qdelay_target = target.clamp(QDELAY_TARGET_LO, QDELAY_TARGET_HI);
    }
}
