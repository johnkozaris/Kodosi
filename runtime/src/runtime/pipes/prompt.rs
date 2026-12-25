//! Words for one agent that a person did not write in its chat, but in the notes or on the canvas,
//! for example. The runtime opens the chat for them as an app does, and closes it again.

use std::time::Duration;

use serde::{Deserialize, de::IgnoredAny};
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

use super::super::Runtime;
use crate::{
    Command, Error, Result,
    agents::{Agent, Spoken},
    chat::{ChatRequest, Frame},
    files::Attached,
    pipe::{CHAT_PIPE, PipeEnds},
    protocol::message_wait,
    terminal::Answer,
};

/// How long a chat has to link to its agent.
const AGENT_WAIT: Duration = Duration::from_secs(8);

pub(in crate::runtime) struct Prompt {
    /// The same words under the same name arrive once.
    pub(in crate::runtime) id: String,
    pub(in crate::runtime) agent: Agent,
    pub(in crate::runtime) text: String,
    pub(in crate::runtime) attached: Attached,
}

impl Runtime {
    pub(in crate::runtime) fn prompt_chat(
        &mut self,
        command: &Command,
        agent: Agent,
        text: String,
        pictures: Vec<String>,
    ) -> Result<()> {
        let session = self.command_session(command)?;
        self.job_capacity()?;
        let opening = self.open_chat(session)?;
        let loading = Attached::load(pictures, Vec::new());
        let giving = async move {
            let prompt = Prompt {
                id: Uuid::now_v7().to_string(),
                agent,
                text,
                attached: loading.await.map_err(Error::before_send)?,
            };
            give(&mut opening.await?, &prompt).await
        };
        self.spawn_for(command, giving, |runtime, command, ()| {
            runtime.result(command);
            Ok(())
        });
        Ok(())
    }

    pub(in crate::runtime) fn open_chat(&self, session: Uuid) -> Result<Answer<PipeEnds>> {
        let (pipe, view) = (Uuid::now_v7(), Uuid::now_v7());
        let chat = self.canvas_target(session)?;
        Ok(chat.open(pipe, view, CHAT_PIPE.to_owned(), self.shown_name()))
    }
}

/// Hands the words to the agent, and waits until its chat has them.
pub(in crate::runtime) async fn give(chat: &mut PipeEnds, prompt: &Prompt) -> Result<()> {
    let destination = timeout(AGENT_WAIT, linked(&mut chat.receiver, prompt.agent)).await;
    let destination = destination.ok().flatten().ok_or_else(away)?;
    let frame = ChatRequest::message_frame(
        destination,
        prompt.id.clone(),
        prompt.text.clone(),
        Some(prompt.agent),
        false,
        &prompt.attached,
    );
    let wait = message_wait(frame.len());
    chat.sender.send(frame).await.map_err(|_| away())?;
    let sent = heard(&mut chat.receiver, |frame| match frame {
        Frame::Sent { id, refusal } if id == prompt.id => Some(refusal),
        _ => None,
    });
    match timeout(wait, sent).await.ok().flatten() {
        Some(None) => Ok(()),
        Some(Some(refusal)) => Err(Error::Refused(refusal)),
        None => Err(Error::Text(text!(
            "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
        ))),
    }
}

/// Waits for what the agent says to words that its chat has. Nothing comes when the connection went.
pub(in crate::runtime) async fn answer(chat: &mut PipeEnds, prompt: &str) -> Option<Spoken> {
    let id = prompt.to_owned();
    let waits = serde_json::to_vec(&ChatRequest::AwaitAnswer { id }).ok()?;
    chat.sender.send(waits).await.ok()?;
    heard(&mut chat.receiver, |frame| match frame {
        Frame::Answered { id, text, failure } if id == prompt => {
            Some(failure.map_or(Ok(text), Err))
        }
        _ => None,
    })
    .await
}

fn away() -> Error {
    Error::Refused(text!(
        "The agent takes no messages now. Send it again once it is back."
    ))
}

async fn heard<T>(
    frames: &mut mpsc::Receiver<Vec<u8>>,
    mut tells: impl FnMut(Frame<IgnoredAny, IgnoredAny>) -> Option<T>,
) -> Option<T> {
    loop {
        let frame = frames.recv().await?;
        if let Some(told) = serde_json::from_slice(&frame).ok().and_then(&mut tells) {
            return Some(told);
        }
    }
}

/// Where a message for this agent goes, as soon as the chat is linked to it.
async fn linked(frames: &mut mpsc::Receiver<Vec<u8>>, agent: Agent) -> Option<String> {
    #[derive(Deserialize)]
    struct Facts {
        agent: Option<String>,
    }
    #[derive(Deserialize)]
    struct Snapshot {
        destination: String,
        facts: Facts,
    }
    #[derive(Deserialize)]
    struct Update {
        changes: Vec<Change>,
    }
    #[derive(Deserialize)]
    struct Change {
        destination: Option<String>,
        facts: Option<Facts>,
    }
    let (mut there, mut place) = (None, String::new());
    loop {
        match serde_json::from_slice::<Frame<Snapshot, Update>>(&frames.recv().await?) {
            Ok(Frame::Snapshot(snapshot)) => {
                (there, place) = (snapshot.facts.agent, snapshot.destination);
            }
            Ok(Frame::Update(update)) => {
                for change in update.changes {
                    if let Some(facts) = change.facts {
                        there = facts.agent;
                    }
                    if let Some(destination) = change.destination {
                        place = destination;
                    }
                }
            }
            _ => {}
        }
        if there.as_deref() == Some(agent.name()) {
            return Some(place);
        }
    }
}
