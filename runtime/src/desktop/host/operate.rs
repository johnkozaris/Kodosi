//! One action in a window: whether it may happen, the work of the helper, and what came of it.

use std::{mem::DropGuard, time::Duration};

use ::desktop::{Action, Effect, Failure, Observation, Operation, Outcome};
use screen::link::Window as Source;
use tokio::time::{Instant, timeout};

use super::{
    CALL, Caller, Session,
    run::{Geometry, Grant, WindowRun},
    viewer::Viewer,
};
use crate::desktop::{
    DesktopActivity as Activity, DesktopCode as Code, DesktopMarker as Marker,
    DesktopPhase as Phase, DesktopReply as Reply,
};

const REQUESTS: usize = 4096;
pub(super) const HANDOFF_FRESH: Duration = Duration::from_secs(3);

/// Reads the whole window.
pub(super) const READ: Operation = Operation::Inspect {
    find: None,
    image: false,
};

#[derive(Clone, Copy)]
pub(super) enum Writer<'a> {
    Agent(Caller),
    Live(&'a Viewer, u64),
}

enum Admitted {
    /// The control began with this answer, and nothing happened since.
    Known(Observation),
    Work(Work),
}

struct Work {
    grant: Grant,
    source: Source,
    point: Option<Marker>,
    live: bool,
    /// The action can have happened even when nobody knows what came of it.
    changes: bool,
}

impl Work {
    fn lost(&self, otherwise: Code) -> Code {
        if self.changes {
            Code::OutcomeUnknown
        } else {
            otherwise
        }
    }
}

const fn activity(op: &Operation) -> Option<Activity> {
    Some(match op {
        Operation::Inspect { .. } | Operation::Crop { .. } => Activity::Inspect,
        Operation::Wait { .. } => Activity::Wait,
        Operation::Act { change, .. } => match change {
            Action::Point { .. } => Activity::Point,
            Action::Click { .. } => Activity::Click,
            Action::Set { .. } => Activity::Set,
            Action::Press { .. } => Activity::Press,
            Action::Type { .. } => Activity::Type,
            Action::Scroll { .. } => Activity::Scroll,
        },
        Operation::ClickAt { .. } => Activity::Click,
        Operation::Drag { .. } => Activity::Drag,
        Operation::Stop {} => return None,
    })
}

impl Session {
    pub(super) async fn execute(
        &self,
        writer: Writer<'_>,
        request: &str,
        run: &str,
        op: Operation,
    ) -> Result<Reply, Code> {
        let limit = match op {
            Operation::Wait { seconds, .. } => CALL + Duration::from_secs(u64::from(seconds)),
            _ => CALL,
        };
        if !self.open() {
            return Err(Code::Refused);
        }
        let admitted = self
            .held(|held| held.id == run, |run| run.admit(writer, request, &op))
            .ok_or(Code::Refused)??;
        let work = match admitted {
            Admitted::Known(observation) => return Ok(Reply::Observed { observation }),
            Admitted::Work(work) => work,
        };
        let abandoned = self.guard(&work.grant, Code::OutcomeUnknown);
        let answer = tokio::select! {
            biased;
            () = work.grant.ended.cancelled() => return Err(work.lost(Code::Paused)),
            answer = timeout(limit, self.carry_out(&work, op)) => {
                answer.unwrap_or(Err(Failure::OutcomeUnknown))
            }
        };
        DropGuard::dismiss(abandoned);
        self.during(&work.grant, |run| run.settle(&work, answer))
            .unwrap_or_else(|| Err(work.lost(Code::Paused)))
    }

    async fn carry_out(&self, work: &Work, op: Operation) -> Result<Outcome, Failure> {
        if work.point.is_some() && work.live {
            return Ok(Outcome::Checked);
        }
        let mut client = self.host.0.worker.lock().await;
        let client = client.as_mut().ok_or(Failure::OutcomeUnknown)?;
        if work.grant.ended.is_cancelled() {
            return Err(Failure::Refused);
        }
        if work.point.is_some() {
            client.check().await.map(|()| Outcome::Checked)
        } else {
            client.call(op).await
        }
    }
}

impl WindowRun {
    fn admit(
        &mut self,
        writer: Writer<'_>,
        request: &str,
        op: &Operation,
    ) -> Result<Admitted, Code> {
        let activity = activity(op).ok_or(Code::Refused)?;
        let live = match writer {
            Writer::Agent(_) if self.state.phase != Phase::Agent => return Err(Code::Paused),
            Writer::Agent(program) if self.program != program || !program.live() => {
                return Err(Code::Refused);
            }
            Writer::Agent(_) => false,
            Writer::Live(viewer, generation) if !self.live_owner(viewer, generation) => {
                return Err(Code::Paused);
            }
            Writer::Live(..) => true,
        };
        if self.expired() || self.ledger.len() >= REQUESTS {
            self.end(Code::Refused);
            return Err(Code::Refused);
        }
        if self.inflight {
            return Err(Code::Busy);
        }
        let source = self.source().ok_or(Code::TargetGone)?;
        if live && !self.proposed(op, &source) {
            return Err(Code::StaleView);
        }
        let marker = self.marker(op, &source, activity)?;
        if !self.ledger.insert(request.to_owned()) {
            return Err(Code::OutcomeUnknown);
        }
        let known = self.view_of(&source).is_some();
        let handoff = self.view.as_mut().and_then(|view| view.handoff.take());
        if let Some((at, observation)) = handoff
            && known
            && *op == READ
            && at.elapsed() <= HANDOFF_FRESH
        {
            return Ok(Admitted::Known(observation));
        }
        let pointing = activity == Activity::Point;
        let (point, marker) = if pointing {
            (Some(marker.ok_or(Code::Unsupported)?), None)
        } else {
            (None, marker)
        };
        self.inflight = true;
        self.state.activity = Some(activity);
        let reading = matches!(activity, Activity::Inspect | Activity::Wait);
        if !reading || self.action_mark.is_none() {
            self.state.marker = marker;
            self.action_mark = None;
        }
        self.state.result = None;
        Ok(Admitted::Work(Work {
            grant: self.grant(),
            source,
            point,
            live,
            changes: !pointing && !reading,
        }))
    }

    /// What came of the work, for the one who asked and for those who look on.
    fn settle(&mut self, work: &Work, answer: Result<Outcome, Failure>) -> Result<Reply, Code> {
        self.inflight = false;
        let failed = matches!(answer, Err(_) | Ok(Outcome::Failed { .. }));
        if work.live && self.state.result == Some(Code::Interrupted) && !failed {
            return Err(Code::Interrupted);
        }
        let Some(source) = self.source().filter(|_| !self.expired()) else {
            self.end(Code::TargetGone);
            return Err(work.lost(Code::TargetGone));
        };
        let stayed = Geometry::of(&source) == Geometry::of(&work.source);
        if failed || !stayed {
            self.clear_marker();
        }
        let (code, reply) = match (answer, &work.point) {
            (Ok(Outcome::Checked), Some(point)) => {
                if !stayed || self.view_of(&source).is_none() {
                    self.invalidate();
                    return Err(Code::StaleView);
                }
                self.state.marker = Some(point.clone());
                let reply = Reply::Status {
                    state: Code::Pointed,
                    result: None,
                };
                (Code::Pointed, reply)
            }
            (Ok(Outcome::Observed { observation }), _) => {
                if !stayed {
                    self.invalidate();
                    return Err(Code::StaleView);
                }
                self.remember(&observation, &source);
                (Code::Observed, Reply::Observed { observation })
            }
            (
                Ok(Outcome::Applied {
                    effect,
                    observation,
                }),
                _,
            ) => {
                self.view = None;
                if let Some(after) = &observation {
                    self.remember(after, &source);
                }
                if work.changes
                    && let Some(marker) = &mut self.state.marker
                {
                    marker.verified = matches!(effect, Effect::Verified | Effect::Unchanged);
                    self.action_mark = Some((
                        Instant::now() + crate::canvas::POINTER_DWELL,
                        Geometry::of(&source),
                    ));
                }
                let sent = work.changes && effect != Effect::Unchanged;
                let reply = Reply::Applied {
                    delivery: if sent { "sent" } else { "none" }.into(),
                    effect,
                    observation,
                };
                (effect.into(), reply)
            }
            (Ok(Outcome::Failed { code: failure }) | Err(failure), _) => {
                let code = failure.into();
                if failure == Failure::UserBusy {
                    self.state.activity = None;
                } else {
                    self.view = None;
                }
                self.state.result = Some(code);
                if matches!(failure, Failure::TargetGone | Failure::OutcomeUnknown) {
                    self.end(code);
                }
                return Err(code);
            }
            _ => {
                self.end(Code::OutcomeUnknown);
                return Err(Code::OutcomeUnknown);
            }
        };
        self.state.result = Some(code);
        self.active = Instant::now();
        Ok(reply)
    }
}
