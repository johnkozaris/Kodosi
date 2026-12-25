//! Words for one agent that a person did not write in its chat, but in the notes for example. The
//! runtime opens the chat for them, waits until it knows its agent, and closes it again.

use std::time::Duration;

use serde::Deserialize;
use tokio::{sync::mpsc, time::timeout};
use uuid::Uuid;

use super::super::Runtime;
use crate::{
    Command, Error, Result,
    agents::Agent,
    chat::{ChatRequest, Frame},
    files::Attached,
    pipe::CHAT_PIPE,
    pipe::PipeEnds,
    protocol::{message_wait, parse_id},
};

/// How long a chat has to link to its agent.
const AGENT_WAIT: Duration = Duration::from_secs(8);

impl Runtime {
    pub(in crate::runtime) fn prompt_chat(&mut self, command: &Command) -> Result<()> {
        let Command::ChatPrompt {
            session_id,
            incarnation_id,
            agent,
            text,
            ..
        } = command
        else {
            return Err(Error::Invalid("expected words for an agent".to_owned()));
        };
        let session = parse_id(session_id)?;
        self.check_incarnation(session, parse_id(incarnation_id)?)?;
        self.job_capacity()?;
        let (pipe, view) = (Uuid::now_v7(), Uuid::now_v7());
        let chat = self.canvas_target(session)?;
        let opening = chat.open(pipe, view, CHAT_PIPE.to_owned(), self.shown_name());
        let (agent, text) = (*agent, text.clone());
        let giving = async move { give(opening.await?, agent, text).await };
        let command = command.clone();
        self.spawn(giving, move |runtime, given, _| match given {
            Ok(()) => runtime.result(&command),
            Err(error) => runtime.error(&command, &error),
        });
        Ok(())
    }
}

async fn give(mut chat: PipeEnds, agent: Agent, text: String) -> Result<()> {
    let destination = timeout(AGENT_WAIT, linked(&mut chat.receiver, agent)).await;
    let destination = destination.ok().flatten().ok_or_else(away)?;
    let id = Uuid::now_v7().to_string();
    let files = Attached::default();
    let frame =
        ChatRequest::message_frame(destination, id.clone(), text, Some(agent), false, &files);
    let wait = message_wait(frame.len());
    chat.sender.send(frame).await.map_err(|_| away())?;
    let answer = timeout(wait, answered(&mut chat.receiver, &id)).await;
    answer.ok().flatten().unwrap_or_else(|| {
        Err(Error::Text(text!(
            "Kodosi does not know whether the message arrived. Look at the chat before you send it again."
        )))
    })
}

fn away() -> Error {
    Error::Refused(text!(
        "The agent takes no messages now. Send it again once it is back."
    ))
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

async fn answered(frames: &mut mpsc::Receiver<Vec<u8>>, message: &str) -> Option<Result<()>> {
    use serde::de::IgnoredAny;
    loop {
        let frame = frames.recv().await?;
        if let Ok(Frame::Sent { id, refusal }) =
            serde_json::from_slice::<Frame<IgnoredAny, IgnoredAny>>(&frame)
            && id == message
        {
            return Some(refusal.map_or(Ok(()), |refusal| Err(Error::Refused(refusal))));
        }
    }
}
