//! What other devices ask of a terminal here.

use serde_json::{Value, json};

use super::*;
use crate::network::CheckpointCut;

type Reply<T> = oneshot::Sender<std::result::Result<T, Text>>;

fn accepted(result: Result<()>) -> std::result::Result<Value, Text> {
    result
        .map(|()| json!({"accepted": true}))
        .map_err(|error| error.text())
}

fn tells(reply: Reply<Value>) -> Done {
    Box::new(|result| drop(reply.send(accepted(result))))
}

impl LocalActor {
    pub(super) async fn host_request(&mut self, request: HostRequest) {
        match request {
            HostRequest::Bootstrap {
                request_id,
                history,
                image_data_bytes,
                reply,
            } => {
                if !reply.is_closed() {
                    let result = self
                        .emulator
                        .ask(move |terminal| terminal.checkpoint(history, image_data_bytes))
                        .await
                        .map_err(|error| error.text())
                        .and_then(|checkpoint| {
                            self.output
                                .send(PublishedFrame::BootstrapBarrier { request_id })
                                .map_err(|_| Text::plain("Terminal publication disconnected."))?;
                            Ok(CheckpointCut {
                                checkpoint: self.metadata_checkpoint(checkpoint),
                                next_sequence: self.sequence,
                            })
                        });
                    drop(reply.send(result));
                }
            }
            HostRequest::ResetPresence { owner } => {
                self.viewers.reset(owner);
                self.tell_presence();
            }
            HostRequest::Connected {
                connection_id,
                user_id,
                device_id,
                lifetime,
            } => {
                if self
                    .viewers
                    .connect(connection_id, user_id, device_id, lifetime)
                {
                    self.tell_presence();
                }
            }
            HostRequest::Document {
                connection_id,
                key,
                name,
                reply,
            } => self.document(connection_id, key, name, reply),
            HostRequest::Disconnected { connection_id } => {
                self.line
                    .take_if(|(line, _)| line.connection == Some(connection_id));
                self.viewers.disconnect(connection_id);
                self.tell_presence();
                self.release(Controller::Remote(connection_id)).await;
            }
            HostRequest::Control {
                connection_id,
                authorization,
                control,
                reply,
                ..
            } => {
                self.host_control(connection_id, authorization, control, reply)
                    .await;
            }
            HostRequest::File {
                authorization,
                file,
                to,
                reply,
                ..
            } => self.host_file(authorization, file, to, reply),
        }
    }

    fn host_file(
        &mut self,
        authorization: CancellationToken,
        file: HostFile,
        to: FileUse,
        reply: Reply<Value>,
    ) {
        if authorization.is_cancelled() {
            drop(reply.send(Err(text!(
                "This connection to the session is no longer authorized."
            ))));
            return;
        }
        match (file, to) {
            (file, FileUse::Paste) => {
                let folder = self.files.clone();
                // An upload never types. Only the final paste control can touch the PTY.
                self.saving.spawn_blocking(move || {
                    if authorization.is_cancelled() || reply.is_closed() {
                        return;
                    }
                    let saved = match file {
                        HostFile::Whole(file) => {
                            crate::terminal::keep_file(&folder, &file).map(Some)
                        }
                        HostFile::Known { name, size, digest } => {
                            Ok(crate::terminal::kept_file(&folder, &name, size, &digest))
                        }
                    };
                    drop(
                        reply.send(
                            saved
                                .map(|path| match path {
                                    Some(path) => {
                                        json!({"key": crate::terminal::name_of(&path)})
                                    }
                                    None => json!({"missing": true}),
                                })
                                .map_err(|error| error.text()),
                        ),
                    );
                });
            }
            (HostFile::Whole(file), FileUse::Canvas | FileUse::Page) => {
                self.viewers.take(file, to == FileUse::Page, reply);
            }
            (HostFile::Known { .. }, FileUse::Canvas | FileUse::Page) => {
                drop(reply.send(Ok(json!({"missing": true}))));
            }
            (_, FileUse::Dosi) => {
                drop(reply.send(Err(crate::text::Text::plain("Not a Dosi session."))));
            }
        }
    }

    fn document(
        &self,
        connection_id: Uuid,
        key: String,
        name: String,
        reply: Reply<crate::canvas::PipeEnds>,
    ) {
        if key != crate::chat::CHAT_PIPE {
            self.viewers.open(connection_id, key, name, reply);
            return;
        }
        let (chat, person) = (self.chat.clone(), self.viewers.person(connection_id));
        tokio::spawn(async move {
            drop(reply.send(chat.attach(person, name).await));
        });
    }

    async fn host_control(
        &mut self,
        connection_id: Uuid,
        authorization: CancellationToken,
        control: TerminalControl,
        reply: Reply<Value>,
    ) {
        if authorization.is_cancelled() || reply.is_closed() {
            drop(reply.send(Err(text!(
                "This connection to the session is no longer authorized."
            ))));
            return;
        }
        let viewer = Controller::Remote(connection_id);
        let result = match control {
            TerminalControl::Paste { names, text } => {
                let paths = names.iter().map(|name| self.files.join(name)).collect();
                let done = |result| {
                    drop(reply.send(match result {
                        Err(Error::Refused(words)) => Ok(json!({"refused": words})),
                        result => accepted(result),
                    }));
                };
                return self
                    .paste(Some(authorization), paths, text, Box::new(done))
                    .await;
            }
            TerminalControl::Input { bytes } => {
                if let Some(write) = self.remote_write(bytes.into(), authorization, reply) {
                    self.type_keys(write);
                }
                return;
            }
            TerminalControl::Message { delivery, text } => {
                if let Some(write) = self.remote_write(text.into(), authorization, reply) {
                    self.take_message(write, delivery, Some(connection_id), None)
                        .await;
                }
                return;
            }
            TerminalControl::Resize { size, claim } => {
                self.apply_resize(viewer, authorization, size, claim).await
            }
            TerminalControl::Focus { focused } => {
                self.focus_view(viewer, authorization, focused, false).await
            }
            TerminalControl::Interrupt => self.interrupt(),
            TerminalControl::Close => {
                self.ends = Some(text!("The session was closed."));
                self.ended = Some(tells(reply));
                return;
            }
            TerminalControl::Canvas { request } => {
                return self.viewers.ask(connection_id, request, reply);
            }
            TerminalControl::Agent { change } => self.change_agent(*change),
            TerminalControl::Seen => {
                if self.viewers.owns(connection_id) {
                    self.say(Said::Seen);
                }
                Ok(())
            }
            TerminalControl::Changes => self.send(Said::ShowChanges),
        };
        drop(reply.send(accepted(result)));
    }

    fn remote_write(
        &self,
        bytes: Bytes,
        authorization: CancellationToken,
        reply: Reply<Value>,
    ) -> Option<PendingWrite> {
        match PendingWrite::new(bytes, &self.input_budget, Some(authorization)) {
            Ok(mut write) => {
                write.done = Some(tells(reply));
                Some(write)
            }
            Err(error) => {
                drop(reply.send(Err(error.text())));
                None
            }
        }
    }
}
