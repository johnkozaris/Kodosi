use kodosi_runtime::text::Text;
use serde_json::{Value, json};

use super::{
    Arc, CommandEnvelope, HashMap, Instance, KODOSI_FFI_BUSY, KODOSI_FFI_DESER_FAILED,
    KODOSI_FFI_OK, Mutex, State, lock,
};

const MAX_PENDING: usize = 256;

fn late() -> Text {
    kodosi_runtime::text!("No answer arrived in time, and Kodosi did not send the request again.")
}

struct Request {
    operation: &'static str,
    deadline: tokio::time::Instant,
}

#[derive(Default)]
pub(super) struct Pending {
    changed: tokio::sync::Notify,
    requests: Mutex<HashMap<String, Request>>,
    scope: Mutex<(Option<String>, u64)>,
}

impl Pending {
    pub(super) fn submit(
        &self,
        envelope: CommandEnvelope,
        send: impl FnOnce(CommandEnvelope) -> i32,
    ) -> i32 {
        let operation = envelope.command.operation();
        if !kodosi_runtime::protocol::answers(operation) {
            return send(envelope);
        }
        let id = envelope.command.request_id();
        let deadline =
            tokio::time::Instant::now() + kodosi_runtime::protocol::answer_time(operation);
        let mut requests = lock(&self.requests);
        if requests.contains_key(id) {
            return KODOSI_FFI_DESER_FAILED;
        }
        if requests.len() >= MAX_PENDING {
            return KODOSI_FFI_BUSY;
        }
        let id = id.to_owned();
        let result = send(envelope);
        if result == KODOSI_FFI_OK {
            let earlier = requests.values().all(|request| request.deadline > deadline);
            requests.insert(
                id,
                Request {
                    operation,
                    deadline,
                },
            );
            drop(requests);
            if earlier {
                self.changed.notify_one();
            }
        }
        result
    }

    #[cfg(feature = "host")]
    pub(super) fn waiting(&self, command: &CommandEnvelope) -> bool {
        !kodosi_runtime::protocol::answers(command.command.operation())
            || lock(&self.requests).contains_key(command.command.request_id())
    }

    pub(super) fn monitor(self: &Arc<Self>, instance: &Instance) -> bool {
        let pending = Arc::clone(self);
        let state = Arc::clone(&instance.state);
        instance.spawn(async move {
            loop {
                let next = lock(&pending.requests)
                    .values()
                    .map(|request| request.deadline)
                    .min();
                let deadline = async {
                    match next {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    biased;
                    () = state.cancel.cancelled() => return,
                    () = pending.changed.notified() => {},
                    () = deadline => pending.expire(&state, tokio::time::Instant::now()),
                }
            }
        })
    }

    fn scoped(&self, mut event: Value) -> Value {
        let (user, epoch) = lock(&self.scope).clone();
        event["accountUserId"] = json!(user);
        event["accountEpoch"] = json!(epoch);
        event
    }
    pub(super) fn deliver(&self, state: &State, event: Value) {
        match event.get("type").and_then(Value::as_str) {
            Some("sharing.approval") => self.wait_for_the_owner(&event),
            Some("sharing.waiting") => {
                self.wait_behind(&event);
                return;
            }
            _ => {}
        }
        if let Some(request) = event.get("requestId").and_then(Value::as_str) {
            let kind = event
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let mut requests = lock(&self.requests);
            let waiting = if kodosi_runtime::protocol::is_final(kind) {
                requests.remove(request).is_some()
            } else {
                requests.contains_key(request)
            };
            drop(requests);
            if !waiting {
                return;
            }
        }
        if let Some(epoch) = event.get("accountEpoch").and_then(Value::as_u64) {
            let user = event
                .get("accountUserId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            *lock(&self.scope) = (user, epoch);
        }
        state.event(event);
    }
    fn wait_for_the_owner(&self, question: &Value) {
        let Some(operation) = question.get("operation").and_then(Value::as_str) else {
            return;
        };
        let until = tokio::time::Instant::now()
            + kodosi_runtime::protocol::APPROVAL_WAIT
            + kodosi_runtime::protocol::answer_time(operation);
        for request in lock(&self.requests)
            .values_mut()
            .filter(|request| request.operation == operation)
        {
            request.deadline = request.deadline.max(until);
        }
    }

    fn wait_behind(&self, waiting: &Value) {
        let Some(request) = waiting.get("requestId").and_then(Value::as_str) else {
            return;
        };
        if let Some(entry) = lock(&self.requests).get_mut(request) {
            entry.deadline = entry.deadline.max(
                tokio::time::Instant::now()
                    + kodosi_runtime::protocol::APPROVAL_WAIT
                    + kodosi_runtime::protocol::answer_time(entry.operation),
            );
        }
    }

    fn refuse(
        &self,
        state: &State,
        request: &str,
        operation: &str,
        message: &Value,
        expired: bool,
    ) {
        let area = operation.split('.').next().unwrap_or(operation);
        let mut event = json!({"type":format!("{area}.error"),
            "requestId":request,"operation":operation,"message":message});
        if expired && matches!(operation, "app.lifecycle" | "app.presence") {
            event["timedOut"] = Value::Bool(true);
        }
        state.event(self.scoped(event));
    }
    #[cfg(feature = "host")]
    pub(super) fn fail(&self, state: &State, request: &str, message: &Value) {
        let entry = lock(&self.requests).remove(request);
        if let Some(entry) = entry {
            self.refuse(state, request, entry.operation, message, false);
        }
    }
    #[cfg(feature = "host")]
    pub(super) fn fail_all(&self, state: &State, message: &Value) {
        let requests: Vec<_> = lock(&self.requests).drain().collect();
        for (request, entry) in requests {
            self.refuse(state, &request, entry.operation, message, false);
        }
    }
    fn expire(&self, state: &State, now: tokio::time::Instant) {
        let due: Vec<_> = lock(&self.requests)
            .extract_if(|_, entry| entry.deadline <= now)
            .collect();
        for (request, entry) in due {
            self.refuse(state, &request, entry.operation, &json!(late()), true);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::{KodosiCallbacks, Uuid, c_void, tests};
    use tokio::time::Instant;

    unsafe extern "C" fn record(json: *const u8, length: usize, userdata: *mut c_void) {
        let events = unsafe { &*userdata.cast::<Mutex<Vec<Value>>>() };
        let json = unsafe { std::slice::from_raw_parts(json, length) };
        lock(events).push(serde_json::from_slice(json).unwrap());
    }

    fn submit(pending: &Pending, mut command: Value) -> Uuid {
        let id = Uuid::now_v7();
        command["requestId"] = json!(id);
        command["accountUserId"] = Value::Null;
        command["accountEpoch"] = json!(0);
        let envelope = serde_json::from_value(command).unwrap();
        assert_eq!(pending.submit(envelope, |_| KODOSI_FFI_OK), KODOSI_FFI_OK);
        id
    }

    #[test]
    fn a_request_ends_once_and_waits_as_long_as_the_owner_may_think() {
        let events = Mutex::new(Vec::<Value>::new());
        let callbacks = KodosiCallbacks {
            on_event: Some(record),
            ..tests::NO_CALLBACKS
        };
        let state = tests::state(callbacks, &events);
        let pending = Pending::default();
        let (session, incarnation) = (Uuid::now_v7(), Uuid::now_v7());
        let share = submit(
            &pending,
            json!({"type":"session.share","sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"userIds":[Uuid::now_v7()],"expectedUserIds":[]}),
        );
        let lost = submit(&pending, json!({"type":"friends.refresh"}));
        let behind = submit(
            &pending,
            json!({"type":"session.attachProject","sessionId":session,
            "expectedRuntimeIncarnationId":incarnation,"projectId":null,"expectedProjectId":null,"expectedUserIds":[]}),
        );
        pending.deliver(
            &state,
            json!({"type":"sharing.approval","approvalId":Uuid::now_v7(),"operation":"session.share",
                "title":"Share?","message":"Ben gets full control.","confirm":"Share","from":"app",
                "accountUserId":"me","accountEpoch":7}),
        );
        pending.deliver(
            &state,
            json!({"type":"sharing.waiting","requestId":behind,"operation":"session.attachProject",
                "message":"Waiting for an earlier request to end.","accountUserId":"me","accountEpoch":7}),
        );
        pending.expire(
            &state,
            Instant::now() + kodosi_runtime::protocol::answer_time("friends.refresh"),
        );
        pending.deliver(
            &state,
            json!({"type":"friends.result","requestId":lost,"accountUserId":"me","accountEpoch":7}),
        );
        for request in [behind, share, share] {
            pending.deliver(&state, json!({"type":"session.result","requestId":request,"accountUserId":"me","accountEpoch":7}));
        }
        let heard = lock(&events);
        let types: Vec<_> = heard.iter().map(|event| event["type"].as_str()).collect();
        assert_eq!(
            types,
            [
                Some("sharing.approval"),
                Some("friends.error"),
                Some("session.result"),
                Some("session.result")
            ],
            "the wait is not the app's to hear, and no answer comes twice"
        );
        assert_eq!(heard[1]["message"], late().to_string());
    }
}
