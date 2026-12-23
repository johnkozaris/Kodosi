//! The documents, chats and videos of a session that an app has open.

use std::{collections::HashMap, path::Path, time::Duration};

use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Runtime, Scope};
use crate::{
    Error, Result,
    canvas::PipeEnds,
    protocol::SessionStatus,
    text::Text,
    video::{SHOWN_QUEUE, TOOK_QUEUE, VideoWatch},
};

mod delivery;
mod messages;
mod pictures;
mod video;

use delivery::{ChatReader, Delivery, News};
use messages::Unanswered;
use pictures::Coming;
pub(super) use pictures::forget_all as forget_pictures;
use video::{Outlet, Video};

const MOST_PIPES: usize = 32;
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// What the apps have open of sessions, and what is on its way over that.
pub(super) struct Pipes {
    open: HashMap<Uuid, Kept>,
    messages: HashMap<String, Unanswered>,
    pictures: Coming,
}

impl Pipes {
    pub(super) fn new(data_root: &Path) -> Self {
        Self {
            open: HashMap::new(),
            messages: HashMap::new(),
            pictures: Coming::new(data_root),
        }
    }

    /// The session that a pipe belongs to.
    pub(super) fn session(&self, pipe: Uuid) -> Option<Uuid> {
        self.open.get(&pipe).map(|kept| kept.session)
    }

    pub(super) fn close(&mut self, pipe: Uuid) {
        self.open.remove(&pipe);
    }

    fn forget_left(&mut self) {
        self.open.retain(|_, kept| !kept.lifetime.is_cancelled());
    }

    fn carries(&self, pipe: Uuid, attempt: Uuid) -> bool {
        self.open
            .get(&pipe)
            .is_some_and(|kept| kept.carries(attempt))
    }

    /// Takes a part of a frame. The last part sends the frame.
    pub(super) fn send(&mut self, pipe: Uuid, more: bool, data: &str, scope: &Scope) -> Result<()> {
        let kept = self.open.get_mut(&pipe).ok_or(Error::NotFound)?;
        kept.within_frame = more;
        let State::Open {
            sender,
            filling,
            skipping,
            ..
        } = &mut kept.state
        else {
            return Ok(());
        };
        if *skipping {
            *skipping = more;
            return Ok(());
        }
        let failure =
            match crate::canvas::append_part(data, filling, crate::canvas::MOST_PIPE_FRAME) {
                Err(base64::DecodeSliceError::DecodeError(_)) => {
                    Error::Invalid("The document part is not valid.".to_owned())
                }
                Err(base64::DecodeSliceError::OutputSliceTooSmall) => {
                    Error::Invalid("The document frame is too long.".to_owned())
                }
                Ok(()) if more || sender.try_send(std::mem::take(filling)).is_ok() => {
                    return Ok(());
                }
                Ok(()) => Error::Busy,
            };
        kept.wait(true);
        kept.fall(None, scope);
        Err(failure)
    }

    fn watch(&mut self, pipe: Uuid) -> Result<VideoWatch> {
        self.forget_left();
        let kept = self.open.get(&pipe).ok_or(Error::NotFound)?;
        if !shows_video(&kept.key) {
            return Err(Error::Invalid("The pipe shows no video.".to_owned()));
        }
        let (shown, shown_here) = mpsc::channel(SHOWN_QUEUE);
        let (took_here, took) = mpsc::channel(TOOK_QUEUE);
        kept.tell(News::Watch(Outlet { shown, took }));
        Ok(VideoWatch {
            shown: shown_here,
            took: took_here,
        })
    }

    pub(super) fn reopen(&mut self, scope: &Scope) {
        for kept in self.open.values_mut() {
            kept.wait(false);
            kept.told = Told::Nothing;
            kept.fall(None, scope);
        }
    }

    pub(super) fn ended(&mut self, pipe: Uuid, attempt: Uuid, carried: bool) {
        if let Some(kept) = self.open.get_mut(&pipe)
            && kept.carries(attempt)
        {
            kept.wait(!carried);
        }
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.open
            .values()
            .filter_map(|kept| match kept.state {
                State::Waiting {
                    at,
                    for_terminal: false,
                } => Some(at),
                _ => None,
            })
            .chain(self.messages.values().map(|message| message.until))
            .min()
    }

    #[cfg(test)]
    pub(super) fn opens(&self) -> bool {
        let opening = |kept: &Kept| matches!(kept.state, State::Opening(_));
        self.open.values().any(opening)
    }
}

struct Kept {
    session: Uuid,
    key: String,
    consumer: Uuid,
    lifetime: CancellationToken,
    news: mpsc::UnboundedSender<News>,
    close: oneshot::Sender<Scope>,
    state: State,
    failures: u32,
    within_frame: bool,
    opened: bool,
    told: Told,
}

#[derive(PartialEq, Eq)]
enum Told {
    Nothing,
    Down(Option<Text>),
}

enum State {
    Waiting {
        at: Instant,
        for_terminal: bool,
    },
    Opening(Uuid),
    Open {
        attempt: Uuid,
        sender: mpsc::Sender<Vec<u8>>,
        filling: Vec<u8>,
        skipping: bool,
    },
}

impl Kept {
    fn tell(&self, news: News) {
        drop(self.news.send(news));
    }

    fn wait(&mut self, failed: bool) {
        self.failures = if failed {
            self.failures.saturating_add(1)
        } else {
            0
        };
        self.state = State::Waiting {
            at: Instant::now() + retry_wait(self.failures),
            for_terminal: false,
        };
    }

    fn fall(&mut self, reason: Option<Text>, scope: &Scope) {
        if reason.is_none() && !self.opened {
            return;
        }
        let told = Told::Down(reason.clone());
        if self.told != told {
            self.told = told;
            self.tell(News::Down {
                reason,
                scope: scope.clone(),
            });
        }
    }

    fn waits_for(&self, attempt: Uuid) -> bool {
        matches!(self.state, State::Opening(opening) if opening == attempt)
    }

    fn carries(&self, attempt: Uuid) -> bool {
        matches!(self.state, State::Open { attempt: open, .. } if open == attempt)
    }
}

fn shows_video(key: &str) -> bool {
    matches!(
        key,
        crate::canvas::BROWSER_PIPE | crate::canvas::SCREEN_PIPE | crate::desktop::WINDOW_PIPE
    )
}

fn retry_wait(failures: u32) -> Duration {
    match failures {
        0 => Duration::ZERO,
        failures => Duration::from_secs(1)
            .saturating_mul(1 << (failures - 1).min(5))
            .min(LONGEST_WAIT),
    }
}

impl Runtime {
    pub(super) fn open_document(
        &mut self,
        session: Uuid,
        pipe: Uuid,
        key: &str,
        consumer: Uuid,
        lifetime: CancellationToken,
    ) -> Result<()> {
        if !self.listed(&session) {
            return Err(Error::NotFound);
        }
        self.pipes.forget_left();
        if self.pipes.open.contains_key(&pipe) {
            return Err(Error::Invalid("The pipe is already open.".to_owned()));
        }
        if self.pipes.open.len() >= MOST_PIPES {
            tracing::warn!(
                pipes = MOST_PIPES,
                "the host keeps the most documents open, so a view waits"
            );
            return Err(Error::Busy);
        }
        let (news, heard) = mpsc::unbounded_channel();
        let (close, closed) = oneshot::channel();
        tokio::spawn(
            Delivery {
                pipe,
                chat: (key == crate::chat::CHAT_PIPE).then(|| {
                    if self.clients.is_app(consumer) {
                        ChatReader::App(None)
                    } else {
                        ChatReader::Other
                    }
                }),
                carrier: self.clients.carrier(consumer),
                scope: self.scope.clone(),
                news: heard,
                ended: self.changes.clone(),
                frames: None,
                carried: false,
                sequence: 0,
                lost_at: None,
                reason: None,
                told: false,
                video: shows_video(key).then(|| Video::new(key == crate::canvas::BROWSER_PIPE)),
            }
            .run(closed),
        );
        self.pipes.open.insert(
            pipe,
            Kept {
                session,
                key: key.to_owned(),
                consumer,
                lifetime,
                news,
                close,
                state: State::Waiting {
                    at: Instant::now(),
                    for_terminal: false,
                },
                failures: 0,
                within_frame: false,
                opened: false,
                told: Told::Nothing,
            },
        );
        Ok(())
    }

    pub(super) fn watch_video(&mut self, pipe: Uuid, reply: oneshot::Sender<Result<VideoWatch>>) {
        drop(reply.send(self.pipes.watch(pipe)));
    }

    pub(super) fn keep_pipes(&mut self) {
        self.pipes.forget_left();
        let scope = self.scope.clone();
        let now = Instant::now();
        let pipes = self.pipes.open.keys().copied().collect::<Vec<_>>();
        for pipe in pipes {
            let Some(session) = self.pipes.open.get(&pipe).map(|kept| kept.session) else {
                continue;
            };
            if !self.listed(&session) {
                if let Some(kept) = self.pipes.open.remove(&pipe) {
                    drop(kept.close.send(scope.clone()));
                }
                continue;
            }
            let runs = self.runs(session);
            let reason =
                (!runs && !self.host_online(session)).then(|| self.offline(session).text());
            let Some(kept) = self.pipes.open.get_mut(&pipe) else {
                continue;
            };
            let State::Waiting { at, for_terminal } = kept.state else {
                continue;
            };
            if !runs {
                kept.state = State::Waiting {
                    at,
                    for_terminal: true,
                };
                kept.fall(reason, &scope);
            } else if for_terminal || at <= now {
                if for_terminal {
                    kept.failures = 0;
                }
                self.open_kept(pipe);
            }
        }
    }

    fn runs(&self, id: Uuid) -> bool {
        self.canvas_target(id).is_ok()
            && (self.serves(&id)
                || self.remote_status(id, self.host_online(id)) == SessionStatus::Running)
    }

    fn open_kept(&mut self, pipe: Uuid) {
        let Some(kept) = self.pipes.open.get(&pipe) else {
            return;
        };
        let opening = self
            .job_capacity()
            .and_then(|()| self.canvas_target(kept.session))
            .map(|target| {
                let attempt = Uuid::now_v7();
                let name = if matches!(
                    kept.key.as_str(),
                    crate::canvas::SCREEN_PIPE | crate::desktop::WINDOW_PIPE
                ) {
                    crate::network::host_label()
                } else {
                    self.sign_in.shown_name()
                };
                let opening = target.open(attempt, kept.consumer, kept.key.clone(), name);
                (attempt, opening)
            });
        let Some(kept) = self.pipes.open.get_mut(&pipe) else {
            return;
        };
        match opening {
            Ok((attempt, opening)) => {
                kept.state = State::Opening(attempt);
                self.spawn(opening, move |runtime, result, current| {
                    runtime.document_opened(pipe, attempt, result, current);
                });
            }
            Err(_) => {
                kept.state = State::Waiting {
                    at: Instant::now() + Duration::from_secs(1),
                    for_terminal: false,
                };
            }
        }
    }

    fn document_opened(
        &mut self,
        pipe: Uuid,
        attempt: Uuid,
        result: Result<PipeEnds>,
        current: bool,
    ) {
        let scope = self.scope.clone();
        let Some(kept) = self
            .pipes
            .open
            .get_mut(&pipe)
            .filter(|kept| kept.waits_for(attempt))
        else {
            return;
        };
        match result {
            Ok(ends) if current => {
                let sender = ends.sender.clone();
                kept.state = State::Open {
                    attempt,
                    sender: ends.sender,
                    filling: Vec::new(),
                    skipping: kept.within_frame,
                };
                kept.opened = true;
                kept.told = Told::Nothing;
                kept.tell(News::Open {
                    attempt,
                    frames: ends.receiver,
                    sender,
                    scope,
                });
            }
            Ok(_) => kept.wait(false),
            Err(error) => {
                kept.wait(true);
                kept.fall(Some(error.text()), &scope);
            }
        }
    }
}
