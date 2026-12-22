//! One action in a window: whether it may happen, the work of the helper, and what came of it.

use super::*;

impl Session {
    pub(super) async fn execute(
        &self,
        writer: Writer<'_>,
        request: &str,
        expected: &str,
        op: Operation,
    ) -> Result<Reply, &'static str> {
        let activity = match &op {
            Operation::Inspect { .. } => Activity::Inspect,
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
            Operation::Stop {} => return Err("refused"),
        };
        let mutating = !matches!(
            activity,
            Activity::Inspect | Activity::Wait | Activity::Point
        );
        let deadline = match op {
            Operation::Wait { seconds, .. } => CALL + Duration::from_secs(u64::from(seconds)),
            _ => CALL,
        };
        let (id, cancel, source, point) = {
            let mut held = lock(&self.host.0.run);
            let run = held
                .as_mut()
                .filter(|r| self.same(r) && r.id == expected)
                .ok_or("refused")?;
            if self.closed() || self.shared() {
                return Err("refused");
            }
            if run.cancellation.is_cancelled() {
                return Err("paused");
            }
            match writer {
                Writer::Agent(program) => {
                    if run.state.phase != Phase::Agent {
                        return Err("paused");
                    }
                    if run.program != program || !program.live() {
                        return Err("refused");
                    }
                }
                Writer::Live(viewer, generation) => {
                    if !run.live_owner(viewer, generation) {
                        return Err("paused");
                    }
                }
            }
            if run.expired() || run.ledger.len() >= REQUESTS {
                let id = run.id.clone();
                drop(held);
                self.stop(Some(&id), "refused");
                return Err("refused");
            }
            if run.inflight {
                return Err("busy");
            }
            let source = run
                .target
                .as_ref()
                .and_then(Target::source)
                .ok_or("target_gone")?;
            if matches!(writer, Writer::Live(..)) {
                run.check_live_operation(&op, &source)?;
            }
            let mut marker = run.marker(&op, &source, activity)?;
            if !run.ledger.insert(request.to_owned()) {
                return Err("outcome_unknown");
            }
            if let Some((at, observation)) = run.handoff.take()
                && matches!(
                    op,
                    Operation::Inspect {
                        find: None,
                        image: false
                    }
                )
                && at.elapsed() <= HANDOFF_FRESH
                && run.geometry == Some(geometry(&source))
            {
                return Ok(Reply::Observed { observation });
            }
            let point = if activity == Activity::Point {
                Some(marker.take().ok_or("unsupported")?)
            } else {
                None
            };
            run.inflight = true;
            run.state.activity = Some(activity);
            run.state.marker = marker;
            run.state.result = None;
            run.changed();
            (run.id.clone(), run.cancellation.clone(), source, point)
        };
        let work = async {
            if point.is_some() && matches!(writer, Writer::Live(..)) {
                return Ok(Outcome::Checked);
            }
            let mut client = self.host.0.worker.lock().await;
            let client = client.as_mut().ok_or(Failure::OutcomeUnknown)?;
            if cancel.is_cancelled() {
                return Err(Failure::Refused);
            }
            if point.is_some() {
                client.check().await.map(|()| Outcome::Checked)
            } else {
                client.call(op).await
            }
        };
        let abandoned = DropGuard::new((), |()| {
            if !cancel.is_cancelled() {
                self.stop(Some(&id), "outcome_unknown");
            }
        });
        let answer = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(if mutating {"outcome_unknown"} else {"paused"}),
            result = timeout(deadline,work) => result.unwrap_or(Err(Failure::OutcomeUnknown)),
        };
        DropGuard::dismiss(abandoned);
        let mut held = lock(&self.host.0.run);
        let Some(run) = held
            .as_mut()
            .filter(|r| r.id == id && !cancel.is_cancelled())
        else {
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "paused"
            });
        };
        run.inflight = false;
        if matches!(writer, Writer::Live(..))
            && run.state.result.as_deref() == Some("interrupted")
            && !matches!(answer, Err(_) | Ok(Outcome::Failed { .. }))
        {
            return Err("interrupted");
        }
        let Some(current) = run
            .target
            .as_ref()
            .and_then(Target::source)
            .filter(|_| !run.expired())
        else {
            drop(held);
            self.stop(Some(&id), "target_gone");
            return Err(if mutating {
                "outcome_unknown"
            } else {
                "target_gone"
            });
        };
        let marker = run.state.marker.take();
        let same_geometry = geometry(&current) == geometry(&source);
        let result = match answer {
            Ok(Outcome::Checked) if point.is_some() => {
                if !same_geometry || run.geometry != Some(geometry(&source)) {
                    run.invalidate();
                    return Err("stale_view");
                }
                run.state.marker = point;
                run.state.result = Some("pointed".into());
                Reply::Status {
                    state: "pointed".into(),
                    result: None,
                }
            }
            Ok(Outcome::Observed { observation }) => {
                if !same_geometry {
                    run.invalidate();
                    return Err("stale_view");
                }
                run.remember(&observation, &current);
                run.state.result = Some("observed".into());
                Reply::Observed { observation }
            }
            Ok(Outcome::Applied {
                effect,
                observation,
            }) => {
                run.clear_view();
                if let Some(after) = &observation {
                    run.remember(after, &current);
                }
                let verified = matches!(effect, Effect::Verified | Effect::Unchanged);
                if same_geometry {
                    run.state.marker = marker.map(|mut m| {
                        m.verified = verified;
                        m
                    });
                }
                let status = match effect {
                    Effect::Verified => "verified",
                    Effect::Unchanged => "unchanged",
                    Effect::NotObserved => "not_observed",
                    Effect::Sent => "sent",
                };
                run.state.result = Some(status.into());
                let delivery = if !mutating || effect == Effect::Unchanged {
                    "none"
                } else {
                    "sent"
                };
                Reply::Applied {
                    delivery: delivery.into(),
                    effect,
                    observation,
                }
            }
            Ok(Outcome::Failed { code }) | Err(code) => {
                let failure = match code {
                    Failure::Busy => "busy",
                    Failure::UserBusy => "user_busy",
                    Failure::StaleView => "stale_view",
                    Failure::Refused => "refused",
                    Failure::TargetGone => "target_gone",
                    Failure::Unsupported => "unsupported",
                    Failure::OutcomeUnknown => "outcome_unknown",
                };
                if code == Failure::UserBusy {
                    run.state.activity = None;
                } else {
                    run.clear_view();
                }
                run.state.result = Some(failure.into());
                run.changed();
                drop(held);
                if matches!(code, Failure::TargetGone | Failure::OutcomeUnknown) {
                    self.stop(Some(&id), failure);
                }
                return Err(failure);
            }
            _ => {
                drop(held);
                self.stop(Some(&id), "outcome_unknown");
                return Err("outcome_unknown");
            }
        };
        run.active = Instant::now();
        run.changed();
        Ok(result)
    }
}
