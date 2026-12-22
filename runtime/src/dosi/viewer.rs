//! Viewer-only actions on the same conversation used by a host.
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
    DosiComputer, DosiVoice,
    chat::{Account, Chat, Message, Output},
};
use crate::{Error, Result};

impl Chat {
    pub(crate) fn share(&mut self, account: Option<(Uuid, String)>, out: &mut Output) {
        let account = account.map(|(user, device)| Account {
            user,
            device,
            computer: String::new(),
        });
        if self.differs(account.as_ref()) {
            self.switch_account(account, out);
        }
    }

    pub(crate) fn handle(&mut self, message: Message, out: &mut Output) {
        match message {
            Message::Written { generation, result } => self.written(generation, result, out),
            Message::Synced { generation, result } => {
                self.synced(generation, result, out);
            }
            Message::Retry { generation } => self.retry(generation, out),
            Message::Gone { generation, turn } => {
                self.gone(generation, &turn, out);
            }
            #[cfg(feature = "host")]
            Message::Saved { .. } | Message::Run(_) => {}
        }
    }

    pub(crate) fn snapshot(&self) -> Value {
        json!({"type":"dosi.snapshot","dosi":self.details()})
    }

    pub(crate) fn send(
        &mut self,
        text: &str,
        attachments: Vec<super::DosiAttachment>,
        context: Option<String>,
        computer: Option<DosiComputer>,
        voice: Option<DosiVoice>,
        out: &mut Output,
    ) -> Result<()> {
        let computer = computer
            .ok_or_else(|| Error::Refused(text!("Choose one of your computers for Dosi.")))?;
        self.ask(text.trim(), attachments, context, computer, voice, out)
    }

    #[cfg_attr(
        feature = "host",
        expect(dead_code, reason = "a computer runs the engine")
    )]
    pub(crate) fn stop(&mut self, out: &mut Output) {
        self.stop_remote(out);
    }

    pub(crate) fn unqueue(&mut self, id: &str, out: &mut Output) -> Result<()> {
        self.take_back(id, out)
    }

    pub(crate) fn answer(
        &mut self,
        item: &str,
        choices: Vec<String>,
        out: &mut Output,
    ) -> Result<()> {
        self.submit_answer(item, choices, out).map(drop)
    }
}
