//! What the runtime does for Dosi on the computer where Dosi runs.

use bytes::Bytes;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{Chat, Command, Error, Output, Result, Runtime};
use crate::{
    dosi::{Failure, Message},
    network,
    protocol::SessionEntry,
    runtime::dosi::Keep,
};

impl Runtime {
    pub(in crate::runtime) const fn dosi_chat(&self) -> &Chat {
        &self.dosi.chat
    }

    pub(in crate::runtime) const fn dosi_chat_mut(&mut self) -> &mut Chat {
        &mut self.dosi.chat
    }

    pub(in crate::runtime) fn freshen_dosi(&mut self) {
        self.dosi.check_fresh();
    }

    /// A command that only the computer where Dosi runs carries out.
    pub(in crate::runtime) fn dosi_here(
        &mut self,
        command: &Command,
        out: &mut Output,
    ) -> Result<Option<Value>> {
        Ok(match command {
            Command::DosiAsk {
                token,
                question,
                options,
                keys,
                multiple,
                terminal,
                ..
            } => {
                self.dosi.ask(
                    token,
                    question.clone(),
                    options.clone(),
                    keys.clone(),
                    *multiple,
                    terminal.clone(),
                    out,
                )?;
                None
            }
            Command::DosiSearch { words, .. } => Some(json!({"found":self.dosi.search(words)})),
            Command::DosiRead { item_id, .. } => Some(json!({"found":self.dosi.read(item_id)?})),
            Command::DosiUse { on, .. } => {
                self.dosi.turn(*on, out);
                self.keep_dosi_canvas();
                None
            }
            Command::DosiConfigure { change, .. } => {
                self.dosi.configure(change, out)?;
                None
            }
            Command::DosiReadFile { file, .. } => {
                Some(json!({"file":self.dosi.read_file(*file, out)}))
            }
            Command::DosiWriteFile {
                file,
                text,
                expected_revision,
                ..
            } => match self
                .dosi
                .write_file(*file, expected_revision, text.as_deref(), out)
            {
                Ok(saved) => Some(json!({"file":saved})),
                Err(error) => {
                    // A local edit discovered by the revision check still needs to sync.
                    self.dosi_output(std::mem::take(out));
                    return Err(error);
                }
            },
            Command::DosiLive { after, .. } => {
                let (version, live) = self.dosi.live_since(*after);
                let mut fields = json!({"liveVersion":version});
                if let Some(live) = live {
                    fields["live"] = json!(live);
                }
                Some(fields)
            }
            Command::DosiWarm { conversation, .. } => {
                self.dosi.warm(conversation, out);
                None
            }
            _ => return Err(Error::Invalid("expected a Dosi command".to_owned())),
        })
    }

    pub(in crate::runtime) fn own_dosi_canvas(&self) -> Option<&SessionEntry> {
        self.here.dosi_canvas.as_ref().map(|canvas| &canvas.entry)
    }

    pub(in crate::runtime) fn dosi_files_here(&self) -> Result<Option<(Uuid, Keep)>> {
        if !self.dosi.is_on() {
            return Err(Error::Refused(text!(
                "Dosi is off on this computer. Turn it on in Settings."
            )));
        }
        let canvas = self.here.dosi_canvas.as_ref().ok_or(Error::NotFound)?;
        let folder = self.dosi.input_folder();
        let keep: Keep =
            Box::new(move |file| Box::pin(crate::dosi::attachments::keep(folder.clone(), file)));
        Ok(Some((canvas.id, keep)))
    }

    pub(in crate::runtime) fn share_dosi(
        &mut self,
        account: Option<(Uuid, String)>,
        new_scope: bool,
        out: &mut Output,
    ) {
        if new_scope || account.is_some() || self.network.restoring_event().is_none() {
            self.dosi.share(account, network::host_label, out);
        }
    }

    /// What follows here from something that Dosi said or did. `news` says that apps heard of it.
    pub(in crate::runtime) fn dosi_told_here(&mut self, news: bool, out: &mut Output) {
        if news {
            if let Some(canvas) = self.here.dosi_canvas.as_ref() {
                canvas
                    .place
                    .canvas
                    .desktop
                    .copilot(&self.here.launcher, self.dosi.desktop_decisions());
            }
            let version = self.dosi.live_version();
            self.here
                .dosi_live
                .send_if_modified(|told| std::mem::replace(told, version) != version);
        }
        self.check_meeting_target();
        let working = self.dosi.works() || self.here.meeting.is_some();
        if working {
            self.postpone_restart();
        }
        self.here.power.dosi_works(working);
        for typing in std::mem::take(&mut out.typing) {
            self.type_for_dosi(&typing.session, typing.text);
        }
    }

    pub(in crate::runtime) fn save_dosi_files(&self, user: Uuid, out: &mut Output) {
        for write in std::mem::take(&mut out.saves) {
            self.dosi_request(move |network, generation| async move {
                let result = network
                    .dosi_save(user, &write)
                    .await
                    .map_err(|error| Failure {
                        retry: error.retry_dosi_save(),
                        message: error.dosi_text(text!("Dosi couldn't update your other devices.")),
                    });
                Message::Saved {
                    generation,
                    edit: write.edit,
                    result,
                }
            });
        }
    }

    fn type_for_dosi(&mut self, session: &str, text: String) {
        let input = self.job_capacity().and_then(|()| {
            // The CLI resolved the name before asking. A later name match can be a different session.
            let id = crate::protocol::parse_id(session)?;
            Ok(self.target(id)?.send_input(Bytes::from(text.into_bytes())))
        });
        match input {
            Ok(input) => self.spawn_for_person(input, |runtime, result| {
                if let Err(error) = result {
                    runtime.dosi_input_failed(&error);
                }
            }),
            Err(error) => self.dosi_input_failed(&error),
        }
    }

    fn dosi_input_failed(&mut self, error: &Error) {
        tracing::warn!(%error, "an answer of Dosi did not reach its terminal");
        self.tell_apps(&json!({
            "type": "session.notice",
            "message": text!("Dosi could not confirm delivery. Check before sending again.")
        }));
    }

    pub(super) fn learn_agents(&mut self, command: &Command, value: &Value) {
        if !matches!(command, Command::InspectAgents { .. }) {
            return;
        }
        if let Ok(catalog) = serde_json::from_value(value.clone()) {
            let mut out = Output::default();
            self.dosi.learn(&catalog, &mut out);
            self.dosi_output(out);
        }
    }
}
