//! What other devices ask of a terminal here.

use super::*;

impl LocalActor {
    pub(super) async fn host_request(&mut self, request: HostRequest) -> Option<Text> {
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
                self.local_view = self.subscribers.has_active();
                self.publish_presence();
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
                    self.publish_presence();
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
                self.publish_presence();
                return self.release(Controller::Remote(connection_id)).await;
            }
            HostRequest::Control {
                connection_id,
                authorization,
                control,
                reply,
                ..
            } => {
                return self
                    .host_control(connection_id, authorization, control, reply)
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
        None
    }

    fn host_file(
        &mut self,
        authorization: CancellationToken,
        file: HostFile,
        to: FileUse,
        reply: oneshot::Sender<std::result::Result<serde_json::Value, Text>>,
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
                                        serde_json::json!({"key": crate::terminal::name_of(&path)})
                                    }
                                    None => serde_json::json!({"missing": true}),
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
                drop(reply.send(Ok(serde_json::json!({"missing": true}))));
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
        reply: oneshot::Sender<std::result::Result<crate::canvas::PipeEnds, Text>>,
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
        reply: oneshot::Sender<std::result::Result<serde_json::Value, Text>>,
    ) -> Option<Text> {
        if authorization.is_cancelled() || reply.is_closed() {
            drop(reply.send(Err(text!(
                "This connection to the session is no longer authorized."
            ))));
            return None;
        }
        let mut fatal = false;
        let result = match control {
            TerminalControl::Paste { names, text } => {
                let paths = names
                    .into_iter()
                    .map(|name| self.files.join(name))
                    .collect();
                self.paste(
                    Some(authorization),
                    paths,
                    text,
                    InputCompletion::Remote(reply),
                )
                .await;
                return None;
            }
            TerminalControl::Input { bytes } => {
                if let Some(write) = self.remote_write(bytes.into(), authorization, reply) {
                    self.type_keys(write);
                }
                return None;
            }
            TerminalControl::Message { delivery, text } => {
                if let Some(write) = self.remote_write(text.into(), authorization, reply) {
                    let kind = InputKind::Message {
                        delivery,
                        connection: Some(connection_id),
                        expected: None,
                    };
                    self.accept_command_input(write, kind).await;
                }
                return None;
            }
            TerminalControl::Resize { size, claim } => self
                .apply_resize(
                    Controller::Remote(connection_id),
                    authorization,
                    size,
                    claim,
                )
                .await
                .map_err(|error| {
                    let (error, diverged) = error.split();
                    fatal = diverged;
                    error
                }),
            TerminalControl::Focus { focused } => {
                let (result, diverged) = self
                    .focus_view(
                        Controller::Remote(connection_id),
                        authorization,
                        focused,
                        false,
                    )
                    .await;
                fatal = diverged
                    || result
                        .as_ref()
                        .is_err_and(|error| !matches!(error, Error::Stale));
                result
            }
            TerminalControl::Interrupt => self.interrupt(),
            TerminalControl::Close => {
                self.host_stop_reply = Some(reply);
                return Some(text!("The session was closed."));
            }
            TerminalControl::Canvas { request } => {
                self.viewers.ask(connection_id, request, reply);
                return None;
            }
            TerminalControl::Agent { change } => self.change_agent(*change),
            TerminalControl::Seen => {
                if self.viewers.owns(connection_id) {
                    drop(self.changes.try_send(SessionChange::Seen { id: self.id }));
                }
                Ok(())
            }
            TerminalControl::Changes => self
                .changes
                .try_send(SessionChange::ShowChanges { id: self.id })
                .map_err(|_| Error::Busy),
        };
        let reason = result.as_ref().err().map(Error::text);
        drop(
            reply.send(
                result
                    .map(|()| serde_json::json!({"accepted":true}))
                    .map_err(|error| error.text()),
            ),
        );
        if fatal {
            return Some(
                reason.unwrap_or_else(|| text!("The terminal could not apply the control.")),
            );
        }
        None
    }
}
