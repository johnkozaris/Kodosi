//! A session as the thing that a command reaches, here or on another computer.

use std::{sync::Arc, time::Duration};

use uuid::Uuid;

use super::Runtime;
use crate::{
    Error, Result,
    terminal::{Answer, Board, Terminal},
    text::Text,
};

const ENTER_PAUSE: Duration = Duration::from_millis(500);

pub(super) type Target = Arc<dyn Terminal>;

/// Types a line and presses Return. A message goes to the agent in the session.
pub(super) fn type_line(target: &Target, text: String, message: bool) -> Answer<()> {
    let target = Arc::clone(target);
    type_with(text, message, move |text, delivery| {
        if message {
            target.message(text, delivery)
        } else {
            target.send_input(text.into())
        }
    })
}

pub(super) fn type_with<F: Future<Output = Result<()>> + Send + 'static>(
    text: String,
    message: bool,
    write: impl Fn(String, Uuid) -> F + Send + 'static,
) -> Answer<()> {
    let delivery = Uuid::now_v7();
    let typed = write(text, delivery);
    Box::pin(async move {
        match typed.await {
            Err(error @ Error::Other(_)) if message => return Err(error.of_input()),
            result => result?,
        }
        tokio::time::sleep(ENTER_PAUSE).await;
        match write("\r".to_owned(), delivery).await {
            Err(error) if message || waits_for_a_person(&error) => Err(Error::EnterHeld),
            result => result,
        }
    })
}

fn waits_for_a_person(error: &Error) -> bool {
    let words = error.text();
    [
        crate::terminal::someone_typing(),
        crate::terminal::agent_asks(),
    ]
    .iter()
    .any(|refusal| refusal.words() == words.words())
}

impl Runtime {
    pub(super) fn target(&self, id: Uuid) -> Result<Target> {
        let remote = || Some(Arc::new(self.views.session(id)?.clone()) as Target);
        self.target_here(id).or_else(remote).ok_or(Error::NotFound)
    }

    pub(super) fn canvas_target(&self, id: Uuid) -> Result<Arc<dyn Board>> {
        let remote = || Some(Arc::new(self.views.session(id)?.clone()) as Arc<dyn Board>);
        self.board_here(id).or_else(remote).ok_or(Error::NotFound)
    }

    pub(super) fn listed(&self, id: &Uuid) -> bool {
        self.serves(id) || self.remotes.contains_key(id)
    }

    pub(super) fn check_incarnation(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let here = self
            .local_entry(id)
            .and_then(|entry| Uuid::parse_str(&entry.incarnation_id).ok());
        let there = || Some(self.remotes.get(&id)?.listed.incarnation_id);
        let expected = here.or_else(there);
        (expected.ok_or(Error::NotFound)? == incarnation).ok_or(Error::Stale)
    }

    pub(super) fn reachable(&self, id: Uuid) -> Result<()> {
        self.host_online(id).ok_or_else(|| self.offline(id))
    }

    pub(super) fn offline(&self, id: Uuid) -> Error {
        Error::Text(self.computer_is(id, false))
    }

    pub(super) fn computer_is(&self, id: Uuid, online: bool) -> Text {
        let host = self
            .remotes
            .get(&id)
            .map(|remote| remote.listed.host_name.as_str());
        match (host, online) {
            (Some(host), true) => text!("{computer} is online.", computer = host),
            (Some(host), false) => text!("{computer} is offline.", computer = host),
            (None, true) => text!("Its computer is online."),
            (None, false) => text!("Its computer is offline."),
        }
    }
}
