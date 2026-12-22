//! A session as the thing that a command reaches, here or on another computer.

use std::{path::PathBuf, pin::Pin, time::Duration};

use bytes::Bytes;
use uuid::Uuid;

use super::{Runtime, input::input_failure};
#[cfg(feature = "host")]
use crate::terminal::TerminalSession;
use crate::{
    Error, Result,
    network::TerminalControl,
    terminal::{RemoteTerminal, Subscription, TerminalPixelGeometry, TerminalSize},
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
    ) -> Pin<Box<dyn Future<Output = std::result::Result<String, crate::text::Text>> + Send>> {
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
    ) -> Pin<
        Box<
            dyn Future<Output = std::result::Result<crate::canvas::CanvasAnswer, crate::text::Text>>
                + Send,
        >,
    > {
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
    ) -> Pin<Box<dyn Future<Output = Result<crate::canvas::PipeEnds>> + Send>> {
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
            Self::Remote(terminal) => {
                let opened = terminal.document(pipe, key, name);
                Box::pin(opened)
            }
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

    pub(super) fn subscribe(&self) -> Pin<Box<dyn Future<Output = Result<Subscription>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.subscribe()),
            Self::Remote(terminal) => Box::pin(terminal.subscribe()),
        }
    }

    pub(super) fn checkpoint(
        &self,
        connection: Uuid,
    ) -> Pin<Box<dyn Future<Output = Result<crate::network::CheckpointCut>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.checkpoint(connection)),
            Self::Remote(terminal) => Box::pin(terminal.checkpoint(connection)),
        }
    }

    pub(super) fn focus(
        &self,
        connection: Uuid,
        focused: bool,
        returning: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.focus(connection, focused, returning)),
            Self::Remote(terminal) => {
                let result = terminal.focus(connection, focused, returning);
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    pub(super) fn read(
        &self,
        history: bool,
    ) -> Pin<Box<dyn Future<Output = Result<String>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.read(history)),
            Self::Remote(terminal) => Box::pin(terminal.read(history)),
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
                let result = terminal
                    .control(
                        None,
                        TerminalControl::Paste {
                            names,
                            text: text.to_owned(),
                        },
                    )
                    .await?;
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

    pub(super) fn send_input(
        &self,
        bytes: Bytes,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.send_input(bytes)),
            Self::Remote(terminal) => Box::pin(terminal.send_input(bytes)),
        }
    }

    pub(super) fn type_line(
        &self,
        text: String,
        message: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        let target = self.clone();
        Self::type_with(text, message, move |bytes, delivery| {
            target.write(bytes, message.then_some(delivery))
        })
    }

    pub(super) fn type_with<F: Future<Output = Result<()>> + Send + 'static>(
        text: String,
        message: bool,
        write: impl Fn(Bytes, Uuid) -> F + Send + 'static,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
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

    pub(super) fn write(
        &self,
        bytes: Bytes,
        delivery: Option<Uuid>,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        let Some(delivery) = delivery else {
            return self.send_input(bytes);
        };
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.message(bytes, delivery)),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    TerminalControl::Message {
                        delivery,
                        bytes: bytes.to_vec(),
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    pub(super) fn change_agent(
        &self,
        change: crate::agents::AgentSettings,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(_) => Box::pin(async {
                Err(Error::Invalid(
                    "expected a terminal on another computer".to_owned(),
                ))
            }),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    TerminalControl::Agent {
                        change: Box::new(change),
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    pub(super) fn ask_changes(&self) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(_) => Box::pin(async {
                Err(Error::Invalid(
                    "expected a terminal on another computer".to_owned(),
                ))
            }),
            Self::Remote(terminal) => {
                let result = terminal.control(None, TerminalControl::Changes);
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    pub(super) fn end(&self, closing: bool) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) if closing => Box::pin(terminal.close()),
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.interrupt()),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    None,
                    if closing {
                        TerminalControl::Close
                    } else {
                        TerminalControl::Interrupt
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
        }
    }

    pub(super) fn resize(
        &self,
        connection: Uuid,
        size: TerminalSize,
        geometry: Option<TerminalPixelGeometry>,
        claim: bool,
    ) -> Pin<Box<dyn Future<Output = Result<()>> + Send>> {
        match self {
            #[cfg(feature = "host")]
            Self::Local(terminal) => Box::pin(terminal.resize(connection, size, geometry, claim)),
            Self::Remote(terminal) => {
                let result = terminal.control(
                    Some(connection),
                    TerminalControl::Resize {
                        rows: size.rows(),
                        cols: size.cols(),
                        width_pixels: geometry.map_or(0, TerminalPixelGeometry::width_pixels),
                        height_pixels: geometry.map_or(0, TerminalPixelGeometry::height_pixels),
                        cell_width_pixels: geometry
                            .map_or(0, TerminalPixelGeometry::cell_width_pixels),
                        cell_height_pixels: geometry
                            .map_or(0, TerminalPixelGeometry::cell_height_pixels),
                        claim,
                    },
                );
                Box::pin(async move { result.await.map(|_| ()) })
            }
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

    pub(super) fn computer_is(&self, id: Uuid, online: bool) -> crate::text::Text {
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
