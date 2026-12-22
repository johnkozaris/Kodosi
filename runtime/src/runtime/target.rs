//! A session as the thing that a command reaches, here or on another computer.

use std::{path::PathBuf, time::Duration};

use bytes::Bytes;
use futures_util::future::BoxFuture;
use uuid::Uuid;

use super::{Runtime, input::input_failure};
#[cfg(feature = "host")]
use crate::terminal::TerminalSession;
use crate::{
    Error, Result,
    network::TerminalControl,
    terminal::{Answer, RemoteTerminal, Subscription, TerminalPixelGeometry, TerminalSize},
    text::Text,
};

#[derive(Clone)]
pub(super) enum CanvasTarget {
    #[cfg(feature = "host")]
    Here {
        canvas: crate::canvas::CanvasHandle,
        chat: Option<crate::chat::ChatHandle>,
    },
    Remote(RemoteTerminal),
}

impl CanvasTarget {
    pub(super) fn attach(
        &self,
        path: PathBuf,
        page: bool,
    ) -> BoxFuture<'static, std::result::Result<String, Text>> {
        let target = self.clone();
        Box::pin(async move {
            let file = crate::terminal::SentFile::read(path, false)
                .await
                .map_err(|error| error.text())?;
            match target {
                #[cfg(feature = "host")]
                Self::Here { canvas, .. } => canvas.attach(file, page).await,
                Self::Remote(terminal) => terminal
                    .attach(
                        file,
                        if page {
                            crate::network::FileUse::Page
                        } else {
                            crate::network::FileUse::Canvas
                        },
                    )
                    .await
                    .map_err(|error| error.text()),
            }
        })
    }

    pub(super) fn canvas(
        &self,
        request: crate::canvas::CanvasRequest,
    ) -> BoxFuture<'static, std::result::Result<crate::canvas::CanvasAnswer, Text>> {
        match self {
            #[cfg(feature = "host")]
            Self::Here { canvas, .. } => {
                let canvas = canvas.clone();
                Box::pin(async move { canvas.request(request).await })
            }
            Self::Remote(terminal) => {
                let answer = terminal.canvas(request);
                Box::pin(async move {
                    let value = answer.await.map_err(|error| error.text())?;
                    serde_json::from_value::<crate::canvas::CanvasAnswer>(value)
                        .ok()
                        .filter(crate::canvas::CanvasAnswer::is_valid)
                        .ok_or_else(crate::protocol::other_version)
                })
            }
        }
    }

    #[cfg_attr(
        not(feature = "host"),
        expect(
            unused_variables,
            clippy::needless_pass_by_value,
            reason = "for a canvas of this computer"
        )
    )]
    pub(super) fn document(
        &self,
        pipe: Uuid,
        key: String,
        name: String,
        person: Option<String>,
        consumer: Uuid,
    ) -> Answer<crate::canvas::PipeEnds> {
        match self {
            #[cfg(feature = "host")]
            Self::Here { canvas, chat } => {
                let (canvas, chat) = (canvas.clone(), chat.clone());
                let view = consumer.to_string();
                let person = person.unwrap_or_else(|| view.clone());
                Box::pin(async move {
                    match chat.filter(|_| key == crate::chat::CHAT_PIPE) {
                        Some(chat) => chat.attach(person, name).await,
                        None => canvas.document(&key, view, person, name, true).await,
                    }
                    .map_err(Error::Text)
                })
            }
            Self::Remote(terminal) => terminal.document(pipe, key, name),
        }
    }
}

#[derive(Clone)]
pub(super) enum TerminalTarget {
    #[cfg(feature = "host")]
    Local(TerminalSession),
    Remote(RemoteTerminal),
}

impl TerminalTarget {
    pub(super) fn unsubscribe(&self, connection: Uuid) {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.unsubscribe(connection),
            Self::Remote(terminal) => terminal.unsubscribe(connection),
        }
    }

    pub(super) fn subscribe(&self) -> Answer<Subscription> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.subscribe(),
            Self::Remote(terminal) => terminal.subscribe(),
        }
    }

    pub(super) fn checkpoint(&self, connection: Uuid) -> Answer<crate::network::CheckpointCut> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.checkpoint(connection),
            Self::Remote(terminal) => terminal.checkpoint(connection),
        }
    }

    pub(super) fn focus(&self, connection: Uuid, focused: bool, returning: bool) -> Answer<()> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.focus(connection, focused, returning),
            Self::Remote(terminal) => terminal.focus(connection, focused, returning),
        }
    }

    pub(super) fn read(&self, history: bool) -> Answer<String> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.read(history),
            Self::Remote(terminal) => terminal.read(history),
        }
    }

    pub(super) async fn paste(
        &self,
        text: &str,
        pictures: &[String],
        files: &[String],
    ) -> Result<()> {
        if matches!(self, Self::Remote(_))
            && pictures.len() + files.len() > crate::terminal::MOST_PASTED_FILES
        {
            return Err(Error::Refused(text!(
                "Kodosi sends up to {most} files at a time to a session of another computer.",
                most = crate::terminal::MOST_PASTED_FILES
            )));
        }
        let mut images = Vec::with_capacity(pictures.len());
        for path in pictures {
            images.push(
                crate::terminal::Picture::read(path.clone())
                    .await
                    .map_err(Error::before_send)?
                    .into_file(),
            );
        }
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => {
                let paths: Vec<_> = files.iter().map(PathBuf::from).collect();
                crate::terminal::all_there(paths.clone())
                    .await
                    .map_err(Error::before_send)?;
                terminal.paste(images, paths, text.to_owned()).await
            }
            Self::Remote(terminal) => {
                let mut names = Vec::with_capacity(images.len() + files.len());
                for image in images {
                    names.push(
                        terminal
                            .attach(image, crate::network::FileUse::Paste)
                            .await
                            .map_err(Error::before_send)?,
                    );
                }
                for path in files {
                    let file = crate::terminal::SentFile::read(path.into(), true)
                        .await
                        .map_err(Error::before_send)?;
                    names.push(
                        terminal
                            .attach(file, crate::network::FileUse::Paste)
                            .await
                            .map_err(Error::before_send)?,
                    );
                }
                let result = terminal.paste(names, text.to_owned()).await?;
                if result["accepted"] == true {
                    Ok(())
                } else if let Some(message) = result.get("refused") {
                    Err(Error::Refused(serde_json::from_value(message.clone())?))
                } else {
                    Err(Error::Text(crate::protocol::other_version()))
                }
            }
        }
    }

    pub(super) fn send_input(&self, bytes: Bytes) -> Answer<()> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.send_input(bytes),
            Self::Remote(terminal) => terminal.send_input(bytes),
        }
    }

    pub(super) fn type_line(&self, text: String, message: bool) -> Answer<()> {
        let target = self.clone();
        Self::type_with(text, message, move |bytes, delivery| {
            target.write(bytes, message.then_some(delivery))
        })
    }

    pub(super) fn type_with<F: Future<Output = Result<()>> + Send + 'static>(
        text: String,
        message: bool,
        write: impl Fn(Bytes, Uuid) -> F + Send + 'static,
    ) -> Answer<()> {
        let delivery = Uuid::now_v7();
        let typed = write(Bytes::from(text), delivery);
        Box::pin(async move {
            match typed.await {
                Err(error @ Error::Other(_)) if message => return Err(input_failure(error)),
                result => result?,
            }
            tokio::time::sleep(ENTER_PAUSE).await;
            match write(Bytes::from_static(b"\r"), delivery).await {
                Err(error) if message || waits_for_a_person(&error) => Err(Error::EnterHeld),
                result => result,
            }
        })
    }

    pub(super) fn write(&self, bytes: Bytes, delivery: Option<Uuid>) -> Answer<()> {
        let Some(delivery) = delivery else {
            return self.send_input(bytes);
        };
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.message(bytes, delivery),
            Self::Remote(terminal) => terminal.tell(TerminalControl::Message {
                delivery,
                bytes: bytes.to_vec(),
            }),
        }
    }

    pub(super) fn change_agent(&self, change: crate::agents::AgentSettings) -> Answer<()> {
        self.tell_other_computer(TerminalControl::Agent {
            change: Box::new(change),
        })
    }

    pub(super) fn ask_changes(&self) -> Answer<()> {
        self.tell_other_computer(TerminalControl::Changes)
    }

    fn tell_other_computer(&self, control: TerminalControl) -> Answer<()> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(_) => crate::terminal::refused(Error::Invalid(
                "expected a terminal on another computer".to_owned(),
            )),
            Self::Remote(terminal) => terminal.tell(control),
        }
    }

    pub(super) fn end(&self, closing: bool) -> Answer<()> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) if closing => Box::pin(terminal.close()),
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.interrupt(),
            Self::Remote(terminal) => terminal.tell(if closing {
                TerminalControl::Close
            } else {
                TerminalControl::Interrupt
            }),
        }
    }

    pub(super) fn resize(
        &self,
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
    ) -> Answer<()> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => terminal.resize(connection, size, geometry, claim),
            Self::Remote(terminal) => terminal.resize(connection, size, geometry, claim),
        }
    }
}

const ENTER_PAUSE: Duration = Duration::from_millis(500);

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
    pub(super) fn target(&self, id: Uuid) -> Result<TerminalTarget> {
        #[cfg(feature = "host")]
        if let Some(local) = self.local.get(&id) {
            return Ok(TerminalTarget::Local(local.terminal.clone()));
        }
        self.remote(id)
            .cloned()
            .map(TerminalTarget::Remote)
            .ok_or(Error::NotFound)
    }

    #[cfg(feature = "host")]
    pub(super) fn hosts(&self, id: &Uuid) -> bool {
        self.local.contains_key(id)
    }

    #[cfg(not(feature = "host"))]
    pub(super) const fn hosts(&self, _id: &Uuid) -> bool {
        false
    }

    #[cfg(feature = "host")]
    pub(super) fn serves(&self, id: &Uuid) -> bool {
        self.hosts(id)
            || self
                .dosi_canvas
                .as_ref()
                .is_some_and(|canvas| canvas.id == *id)
    }

    #[cfg(not(feature = "host"))]
    pub(super) const fn serves(&self, _id: &Uuid) -> bool {
        false
    }

    pub(super) fn listed(&self, id: &Uuid) -> bool {
        self.serves(id) || self.remotes.contains_key(id)
    }

    pub(super) fn canvas_target(&self, id: Uuid) -> Result<CanvasTarget> {
        #[cfg(feature = "host")]
        if let Some(canvas) = self.dosi_canvas.as_ref().filter(|canvas| canvas.id == id) {
            return Ok(CanvasTarget::Here {
                canvas: canvas.place.canvas.clone(),
                chat: None,
            });
        }
        let target = self.target(id)?;
        Ok(match target {
            #[cfg(feature = "host")]
            TerminalTarget::Local(terminal) => CanvasTarget::Here {
                canvas: terminal.canvas,
                chat: Some(terminal.chat),
            },
            TerminalTarget::Remote(terminal) => CanvasTarget::Remote(terminal),
        })
    }

    pub(super) fn check_incarnation(&self, id: Uuid, incarnation: Uuid) -> Result<()> {
        let expected = self
            .remotes
            .get(&id)
            .and_then(|entry| Uuid::parse_str(&entry.incarnation_id).ok());
        #[cfg(feature = "host")]
        let expected = self
            .local
            .get(&id)
            .map(|local| local.terminal.incarnation_id)
            .or(expected);
        (expected.ok_or(Error::NotFound)? == incarnation).ok_or(Error::Stale)
    }
}

impl Runtime {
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
            .and_then(|entry| entry.host_name.as_deref());
        match (host, online) {
            (Some(host), true) => text!("{computer} is online.", computer = host),
            (Some(host), false) => text!("{computer} is offline.", computer = host),
            (None, true) => text!("Its computer is online."),
            (None, false) => text!("Its computer is offline."),
        }
    }
}
