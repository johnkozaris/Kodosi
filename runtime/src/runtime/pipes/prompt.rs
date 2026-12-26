//! Words for one agent that a person did not write in its chat, but in the notes or on the canvas,
//! for example. The runtime opens the chat for them as an app does, and closes it again.

use std::time::Duration;

use serde::{Deserialize, de::IgnoredAny};
use tokio::{
    sync::mpsc,
    time::{Instant, timeout, timeout_at},
};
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
    text::Text,
};

/// How long a chat has to come. Its first frame is all of it.
const CHAT_WAIT: Duration = Duration::from_secs(30);
/// How long it then has to link to its agent.
const AGENT_WAIT: Duration = Duration::from_secs(8);

pub(in crate::runtime) struct Prompt {
    /// The same words under the same name arrive once.
    pub(in crate::runtime) id: String,
    pub(in crate::runtime) agent: Agent,
    pub(in crate::runtime) text: String,
    pub(in crate::runtime) attached: Attached,
    /// Somebody waits for the answer.
    pub(in crate::runtime) waits: bool,
}

/// Why an agent does not have the words.
pub(in crate::runtime) enum Missed {
    /// It does not take them.
    Refused(Text),
    /// The connection went before they were out.
    Unsent,
    /// Nobody knows whether they arrived.
    Unconfirmed,
}

impl From<Missed> for Error {
    fn from(missed: Missed) -> Self {
        match missed {
            Missed::Refused(why) => Self::Refused(why),
            Missed::Unsent => Self::Refused(away()),
            Missed::Unconfirmed => Self::Text(text!(
                "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
            )),
        }
    }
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
                waits: false,
            };
            Ok(give(&mut opening.await?, &prompt).await?)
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
pub(in crate::runtime) async fn give(
    chat: &mut PipeEnds,
    prompt: &Prompt,
) -> std::result::Result<(), Missed> {
    let destination = linked(&mut chat.receiver, prompt.agent).await?;
    let frame = ChatRequest::message_frame(
        destination,
        prompt.id.clone(),
        prompt.text.clone(),
        Some(prompt.agent),
        prompt.waits,
        false,
        &prompt.attached,
    );
    let wait = message_wait(frame.len());
    let sent = chat.sender.send(frame).await;
    sent.map_err(|_| Missed::Unsent)?;
    let sent = heard(&mut chat.receiver, |frame| match frame {
        Frame::Sent { id, refusal } if id == prompt.id => Some(refusal),
        _ => None,
    });
    match timeout(wait, sent).await.ok().flatten() {
        Some(None) => Ok(()),
        Some(Some(refusal)) => Err(Missed::Refused(refusal)),
        None => Err(Missed::Unconfirmed),
    }
}

/// Waits for what the agent says to words that its chat has, and for the keys of the files that it showed for
/// that. Nothing comes when the connection went.
pub(in crate::runtime) async fn answer(
    chat: &mut PipeEnds,
    prompt: &str,
) -> Option<(Spoken, Vec<String>)> {
    let id = prompt.to_owned();
    let waits = serde_json::to_vec(&ChatRequest::AwaitAnswer { id }).ok()?;
    chat.sender.send(waits).await.ok()?;
    heard(&mut chat.receiver, |frame| match frame {
        Frame::Answered {
            id,
            text,
            shown,
            failure,
        } if id == prompt => Some((failure.map_or(Ok(text), Err), shown)),
        _ => None,
    })
    .await
}

/// Takes back what the agent did not read yet. What it reads already stays with it. A connection that closes at
/// once can leave this frame behind, so it stays until the chat says that no answer comes.
pub(in crate::runtime) async fn take_back(chat: &mut PipeEnds, prompt: &str) {
    let id = prompt.to_owned();
    if let Ok(frame) = serde_json::to_vec(&ChatRequest::Unqueue { id })
        && chat.sender.send(frame).await.is_ok()
    {
        drop(timeout(AGENT_WAIT, answer(chat, prompt)).await);
    }
}

fn away() -> Text {
    text!("The agent takes no messages now. Send it again once it is back.")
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
async fn linked(
    frames: &mut mpsc::Receiver<Vec<u8>>,
    agent: Agent,
) -> std::result::Result<String, Missed> {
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
    let mut by = Instant::now() + CHAT_WAIT;
    loop {
        let frame = timeout_at(by, frames.recv()).await;
        let frame = frame.map_err(|_| Missed::Refused(away()))?;
        let frame = frame.ok_or(Missed::Unsent)?;
        match serde_json::from_slice::<Frame<Snapshot, Update>>(&frame) {
            Ok(Frame::Snapshot(snapshot)) => {
                (there, place) = (snapshot.facts.agent, snapshot.destination);
                by = Instant::now() + AGENT_WAIT;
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
            return Ok(place);
        }
    }
}
