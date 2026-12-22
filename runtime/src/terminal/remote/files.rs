//! The files that this device brings to a session on another computer, one after the other.

use super::*;

const MOST_WAITING: usize = 8;

pub(super) struct Outgoing {
    pub(super) file: SentFile,
    pub(super) to: FileUse,
    pub(super) done: Reply<String>,
}

impl Outgoing {
    fn size(&self) -> u64 {
        self.file.bytes.len() as u64
    }

    fn is(&self, state: FileState, sent: u64, message: Option<Text>) -> Told {
        Told::File {
            name: self.file.name.clone(),
            state,
            sent,
            total: self.size(),
            message,
        }
    }
}

struct Sending {
    file: Outgoing,
    result: BoxFuture<'static, crate::network::Result<Option<String>>>,
}

#[derive(Default)]
pub(super) struct Files {
    waiting: VecDeque<Outgoing>,
    /// When the waiting files give up on a connection that does not come.
    pub(super) due: Option<Instant>,
    sending: Option<Sending>,
}

impl Files {
    pub(super) fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.sending.is_none()
    }

    /// Waits for the file that is on its way, and gives it back with what came of it.
    pub(super) async fn sent(&mut self) -> (Outgoing, std::result::Result<Option<String>, Text>) {
        let Some(sending) = &mut self.sending else {
            return std::future::pending().await;
        };
        let result = sending.result.as_mut().await;
        match self.sending.take() {
            Some(sending) => (sending.file, result.map_err(|error| error.text())),
            None => std::future::pending().await,
        }
    }

    pub(super) fn refuse(&mut self, only: Option<FileUse>, reason: &Text) {
        for waiting in std::mem::take(&mut self.waiting) {
            if only.is_none_or(|to| waiting.to == to) {
                drop(waiting.done.send(Err(Error::Text(reason.clone()))));
            } else {
                self.waiting.push_back(waiting);
            }
        }
    }
}

impl RemoteActor {
    pub(super) fn queue_file(&mut self, file: Outgoing) {
        let lost = matches!(self.link, Link::Lost(_));
        if self.link.lost_too_long() || lost && file.to == FileUse::Paste {
            drop(file.done.send(Err(Error::Refused(reconnecting()))));
        } else if self.files.waiting.len() >= MOST_WAITING {
            drop(file.done.send(Err(Error::Refused(text!(
                "Kodosi still sends earlier files to this session. Send this in a moment."
            )))));
        } else if !file.done.is_closed() {
            self.files.waiting.push_back(file);
        }
    }

    pub(super) async fn send_next_file(&mut self) {
        let due = self.files.due.take();
        if self.files.sending.is_some() || self.files.waiting.is_empty() {
            return;
        }
        let now = Instant::now();
        if due.is_some_and(|due| now >= due) {
            return self.files.refuse(None, &reconnecting());
        }
        if self.link != Link::Open || !self.connection.session.dosi && !self.screen.is_there() {
            // Only a missing connection or screen counts, never a healthy file ahead of this one.
            let since = match self.link {
                Link::Lost(since) => since,
                _ => now,
            };
            self.files.due = due.or(Some(since + RECONNECT_WAIT));
            return;
        }
        let Some(file) = self.files.waiting.pop_front() else {
            return;
        };
        let result = Box::pin(self.host.send_file(file.file.clone(), file.to));
        self.tell(file.is(FileState::Sending, 0, None)).await;
        self.files.sending = Some(Sending { file, result });
    }

    pub(super) async fn file_progress(&mut self, sent: u64, total: u64) {
        let sending = self.files.sending.as_ref().map(|sending| &sending.file);
        if let Some(file) = sending.filter(|file| file.size() == total) {
            let progress = file.is(FileState::Sending, sent, None);
            self.tell(progress).await;
        }
    }

    pub(super) async fn file_sent(
        &mut self,
        file: Outgoing,
        result: std::result::Result<Option<String>, Text>,
    ) {
        let result = result.and_then(|key| key.ok_or_else(crate::protocol::other_version));
        self.tell(match &result {
            Ok(_) => file.is(FileState::Sent, file.size(), None),
            Err(reason) => file.is(FileState::Failed, 0, Some(reason.clone())),
        })
        .await;
        drop(file.done.send(result.map_err(Error::Text)));
    }

    /// The connection is gone, and with it the file on its way.
    pub(super) async fn stop_file(&mut self, reason: Text) {
        if let Some(sending) = self.files.sending.take() {
            self.file_sent(sending.file, Err(reason)).await;
        }
    }
}
