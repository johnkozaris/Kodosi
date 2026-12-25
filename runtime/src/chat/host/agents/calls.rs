//! The calls to the server of an agent, each with what follows from its answer.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::chat::host::state::Chat;

/// Gets the agent and its chat, the time of the answer, and the result or the error.
type Then<A> = Box<dyn FnOnce(&mut A, &mut Chat, u64, Result<&Value, &Value>) + Send>;

pub(super) struct Calls<A> {
    made: u64,
    /// What the link did not collect yet.
    left: Vec<Value>,
    open: HashMap<u64, Then<A>>,
}

impl<A> Default for Calls<A> {
    fn default() -> Self {
        Self {
            made: 0,
            left: Vec::new(),
            open: HashMap::new(),
        }
    }
}

impl<A> Calls<A> {
    pub(super) fn ask(
        &mut self,
        method: &str,
        params: Value,
        then: impl FnOnce(&mut A, &mut Chat, u64, Result<&Value, &Value>) + Send + 'static,
    ) {
        self.made += 1;
        self.left
            .push(json!({"n": self.made, "m": method, "p": params}));
        self.open.insert(self.made, Box::new(then));
    }

    /// Says something that has no answer.
    pub(super) fn tell(&mut self, method: &str, params: Value) {
        self.left.push(json!({"m": method, "p": params}));
    }

    /// Nothing follows any more from what was asked before.
    pub(super) fn clear(&mut self) {
        self.left.clear();
        self.open.clear();
    }

    /// The link sends these to the server.
    pub(super) fn take(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.left)
    }

    /// Takes back the calls that `over` picks by what they carry, unless they are on their way.
    pub(super) fn drop(&mut self, over: impl Fn(&Value) -> bool) {
        let open = &mut self.open;
        self.left.retain(|call| {
            let over = over(&call["p"]);
            if over {
                open.retain(|n, _| call["n"] != *n);
            }
            !over
        });
    }

    pub(super) fn answered(&mut self, reply: &Value) -> Option<Then<A>> {
        self.open.remove(&reply["n"].as_u64()?)
    }
}

/// The result of a call, or its error.
pub(super) fn outcome(reply: &Value) -> Result<&Value, &Value> {
    match &reply["r"] {
        Value::Null => Err(&reply["e"]),
        result => Ok(result),
    }
}
