//! A session as the thing that a command reaches, here or on another computer.

use std::{sync::Arc, time::Duration};

use uuid::Uuid;

use crate::runtime::Runtime;
use crate::{
    Error, Result,
    terminal::{Answer, Board, Terminal},
};

const ENTER_PAUSE: Duration = Duration::from_millis(500);

pub(in crate::runtime) type Target = Arc<dyn Terminal>;

/// Types a line and presses Return. A message goes to the agent in the session.
pub(in crate::runtime) fn type_line(target: &Target, text: String, message: bool) -> Answer<()> {
    let target = Arc::clone(target);
    type_with(text, message, move |text, delivery| {
        if message {
            target.message(text, delivery)
        } else {
            target.send_input(text.into())
        }
    })
}

pub(in crate::runtime) fn type_with<F: Future<Output = Result<()>> + Send + 'static>(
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
    pub(in crate::runtime) fn target(&self, id: Uuid) -> Result<Target> {
        let remote = || Some(Arc::new(self.views.session(id)?.clone()) as Target);
        self.here.target(id).or_else(remote).ok_or(Error::NotFound)
    }

    pub(in crate::runtime) fn canvas_target(&self, id: Uuid) -> Result<Arc<dyn Board>> {
        let remote = || Some(Arc::new(self.views.session(id)?.clone()) as Arc<dyn Board>);
        self.board_here(id).or_else(remote).ok_or(Error::NotFound)
    }

    pub(in crate::runtime) fn listed(&self, id: &Uuid) -> bool {
        self.here.serves(id) || self.remotes.has(*id)
    }

    pub(in crate::runtime) fn check_incarnation(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let expected = self.here.run(id).or_else(|| self.remotes.run(id));
        (expected.ok_or(Error::NotFound)? == incarnation).ok_or(Error::Stale)
    }

    pub(in crate::runtime) fn reachable(&self, id: Uuid) -> Result<()> {
        self.remotes
            .is_online(id)
            .ok_or_else(|| self.remotes.offline(id))
    }
}
