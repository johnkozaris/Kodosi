//! The questions that wait for the owner's OK in the app.

use serde_json::{Value, json};
use tokio::time::Instant;
use uuid::Uuid;

use super::{
    super::Runtime,
    Held, Origin, Queued,
    gates::{Question, trusting},
    shown,
};
use crate::{
    Command, Error, Event, Result, network,
    protocol::{
        APPROVAL_READ, APPROVAL_WAIT, ApprovalOutcome, ClientKind, answer_time, parse_id, short_id,
    },
    text::Text,
};

pub(super) const MOST_APPROVALS: usize = 8;

pub(super) fn others_first() -> Text {
    text!("Other requests wait for your OK in the Kodosi app. Answer them first.")
}

enum Asked {
    Command(Box<Held>),
    SignIn(network::SignIn),
}

impl Asked {
    fn gone(&self) -> bool {
        match self {
            Self::Command(held) => held.requester.lifetime.is_cancelled(),
            Self::SignIn(sign_in) => sign_in.reply.is_closed(),
        }
    }

    fn end(self, runtime: &Runtime, why: &Error) {
        match self {
            Self::Command(held) => runtime.error(&held.command, why),
            Self::SignIn(sign_in) => drop(sign_in.reply.send(Err(match why {
                Error::Stale => network::Error::Stale,
                Error::NotAllowed(text) => network::Error::NotAllowed(text.clone()),
                why => network::Error::Text(why.text()),
            }))),
        }
    }
}

pub(in crate::runtime) struct Approval {
    asked: Asked,
    question: Value,
    until: Instant,
}

impl Runtime {
    pub(super) fn ask_about(&mut self, held: Held, question: &Question) -> Result<()> {
        self.can_ask()?;
        let operation = held.command.operation();
        let request = held.command.request_id().to_owned();
        let origin = held.requester.origin;
        let until = self.ask_owner(
            Asked::Command(Box::new(held)),
            question,
            origin,
            operation,
            &request,
        );
        self.hold_lane(&request, until + answer_time(operation));
        Ok(())
    }

    fn can_ask(&self) -> Result<()> {
        if self.apps().next().is_none() {
            return Err(Error::Refused(text!(
                "Open Kodosi on this computer to approve, or start the action in Kodosi on another of your devices."
            )));
        }
        if self.approvals.len() >= MOST_APPROVALS {
            return Err(Error::Refused(others_first()));
        }
        Ok(())
    }

    fn ask_owner(
        &mut self,
        asked: Asked,
        question: &Question,
        origin: Origin,
        operation: &str,
        request: &str,
    ) -> Instant {
        let id = Uuid::now_v7();
        let from = match origin {
            Origin::App => ClientKind::App,
            Origin::Command | Origin::Device => ClientKind::Command,
        };
        let shown = json!({"type":"sharing.approval","approvalId":id,"operation":operation,
            "title":question.title,"message":question.message,"consent":question.consent,
            "confirm":question.confirm,
            "asker":(from == ClientKind::Command).then(|| text!("The kodosi command asked for this.")),
            "readSeconds":APPROVAL_READ.as_secs()});
        self.tell_apps(&shown);
        if from == ClientKind::Command {
            self.tell_waiting(
                request,
                operation,
                &text!("Waiting for your OK in the Kodosi app."),
            );
        }
        let until = Instant::now() + APPROVAL_WAIT;
        self.approvals.insert(
            id,
            Approval {
                asked,
                question: shown,
                until,
            },
        );
        until
    }

    pub(super) fn tell_waiting(&self, request: &str, operation: &str, message: &Text) {
        self.emit(json!({"type":"sharing.waiting","requestId":request,
            "operation":operation,"message":message}));
    }

    pub(super) fn answer_sharing(
        &mut self,
        command: &Command,
        approval: &str,
        allow: bool,
        origin: Origin,
    ) -> Result<()> {
        if origin != Origin::App {
            return Err(Error::Refused(text!(
                "Only the Kodosi app can allow sharing."
            )));
        }
        self.expire_approvals();
        let outcome = if allow {
            ApprovalOutcome::Allowed
        } else {
            ApprovalOutcome::Refused
        };
        let asked = self
            .end_approval(parse_id(approval)?, outcome)
            .ok_or_else(|| Error::Refused(text!("This request has already ended.")))?
            .asked;
        self.result(command);
        let refused = Error::NotAllowed(text!("You did not allow this in Kodosi."));
        match asked {
            Asked::Command(held) => {
                let asked = held.command.clone();
                let outcome = if allow {
                    self.run_held(*held)
                } else {
                    Err(refused)
                };
                if let Err(error) = outcome {
                    self.error(&asked, &error);
                }
            }
            Asked::SignIn(sign_in) if allow => drop(sign_in.reply.send(Ok(()))),
            asked @ Asked::SignIn(_) => asked.end(self, &refused),
        }
        Ok(())
    }

    fn end_approval(&mut self, id: Uuid, outcome: ApprovalOutcome) -> Option<Approval> {
        let approval = self.approvals.remove(&id)?;
        self.tell_apps(&json!({"type":"sharing.approvalEnded","approvalId":id,"outcome":outcome}));
        Some(approval)
    }

    pub(in crate::runtime) fn expire_approvals(&mut self) {
        let now = Instant::now();
        let ended = self
            .approvals
            .iter()
            .filter(|(_, approval)| approval.until <= now || approval.asked.gone())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ended {
            if let Some(approval) = self.end_approval(id, ApprovalOutcome::Expired) {
                approval.asked.end(
                    self,
                    &Error::NotAllowed(text!("Kodosi did not get your OK in time.")),
                );
            }
        }
    }

    pub(in crate::runtime) fn forget_approvals(&mut self) {
        let ids = self.approvals.keys().copied().collect::<Vec<_>>();
        for id in ids {
            if let Some(approval) = self.end_approval(id, ApprovalOutcome::Expired) {
                approval.asked.end(self, &Error::Stale);
            }
        }
        for Queued { held, .. } in std::mem::take(&mut self.lane.queued) {
            self.error(&held.command, &Error::Stale);
        }
        self.lane.running = None;
    }

    pub(in crate::runtime) fn approvals_due(&self) -> Option<Instant> {
        self.approvals
            .values()
            .map(|approval| approval.until)
            .chain(self.lane_due())
            .min()
    }

    pub(in crate::runtime) fn open_questions(&self, consumer: Uuid) -> Vec<Event> {
        if !self
            .consumers
            .get(&consumer)
            .is_some_and(|joined| joined.origin == Origin::App)
        {
            return Vec::new();
        }
        self.approvals
            .values()
            .filter_map(|approval| {
                let mut event = self.event(approval.question.clone()).ok()?;
                event.recipient = Some(consumer);
                Some(event)
            })
            .collect()
    }

    pub(in crate::runtime) fn show_approvals(&self, consumer: Uuid) {
        for event in self.open_questions(consumer) {
            self.send_event(event);
        }
    }

    pub(in crate::runtime) fn sign_in_asked(&mut self, sign_in: network::SignIn) {
        let running = self.taken_by(&sign_in.user_id);
        if running == 0 {
            drop(sign_in.reply.send(Ok(())));
            return;
        }
        let refusal = if self.apps().next().is_none() {
            Some(text!(
                "Close the sessions on this computer, or sign in from the Kodosi app."
            ))
        } else if self.approvals.len() >= MOST_APPROVALS {
            Some(others_first())
        } else {
            None
        };
        if let Some(refusal) = refusal {
            drop(sign_in.reply.send(Err(network::Error::Text(refusal))));
            return;
        }
        let account = if sign_in.handle.is_empty() {
            short_id(&sign_in.user_id).to_owned()
        } else {
            shown(&sign_in.handle)
        };
        let message = if running == 1 {
            text!(
                "The session that runs on this computer moves to that account, which gets full control of it."
            )
        } else {
            text!(
                "The {count} sessions that run on this computer move to that account, which gets full control of them.",
                count = running
            )
        };
        let question = Question {
            title: text!("Sign in as {account}?", account = &account),
            message,
            consent: trusting(account),
            confirm: text!("Sign in"),
        };
        let request = sign_in.request_id.clone();
        self.ask_owner(
            Asked::SignIn(sign_in),
            &question,
            Origin::Command,
            "auth.login.start",
            &request,
        );
    }

    #[cfg(feature = "host")]
    fn taken_by(&self, user: &str) -> usize {
        if self.sign_in_origin != Some(Origin::Command)
            || self
                .terminals_owner
                .as_ref()
                .is_none_or(|owner| owner == user)
        {
            return 0;
        }
        self.local
            .values()
            .filter(|local| local.comes_back())
            .count()
    }

    #[cfg(not(feature = "host"))]
    const fn taken_by(&self, _user: &str) -> usize {
        0
    }
}
