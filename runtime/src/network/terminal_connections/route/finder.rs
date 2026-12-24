//! Looks for a straight path between two devices, and tells the other one how.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::sync::{mpsc, watch};
use tokio_util::task::AbortOnDropHandle;
use uuid::Uuid;

use super::{
    super::{peers::RelayPlace, wire::Frame},
    Paths,
};
use crate::network::{
    Error,
    terminal_connections::{
        STABLE_CONNECTION,
        link::{self, Link},
        peers::{self, Peers},
    },
};

const ANSWER_WAIT: Duration = Duration::from_secs(10);

pub(in super::super) struct Finder {
    frames: mpsc::Receiver<Frame>,
    side: Side,
    _place: Option<RelayPlace>,
}

enum Side {
    Viewer {
        answers: watch::Sender<Vec<SocketAddr>>,
        _looking: AbortOnDropHandle<()>,
    },
    #[cfg(feature = "host")]
    Host {
        peers: Arc<Peers>,
        paths: Paths,
        key: Vec<u8>,
        pipe: Uuid,
        own: bool,
        frames: mpsc::Sender<Frame>,
        answering: Option<AbortOnDropHandle<()>>,
    },
}

impl Finder {
    pub(in super::super) fn viewer(
        peers: Arc<Peers>,
        paths: Paths,
        (host_key, pipe, own): (Vec<u8>, Uuid, bool),
        link: Arc<Link>,
    ) -> Self {
        let (frames, outgoing) = mpsc::channel(4);
        let (answers, answered) = watch::channel(Vec::new());
        let place = RelayPlace::new(&peers, pipe);
        let to = (host_key, pipe, own, link);
        let looking = tokio::spawn(look(peers, paths, to, frames, answered));
        Self {
            frames: outgoing,
            side: Side::Viewer {
                answers,
                _looking: AbortOnDropHandle::new(looking),
            },
            _place: Some(place),
        }
    }

    /// Looks for nothing.
    #[cfg(test)]
    pub(in super::super) fn idle() -> Self {
        Self {
            frames: mpsc::channel(1).1,
            side: Side::Viewer {
                answers: watch::Sender::default(),
                _looking: AbortOnDropHandle::new(tokio::spawn(std::future::pending())),
            },
            _place: None,
        }
    }

    #[cfg(feature = "host")]
    pub(in super::super) fn host(
        peers: Arc<Peers>,
        paths: Paths,
        (viewer_key, pipe, own): (Vec<u8>, Uuid, bool),
    ) -> Self {
        let (frames, outgoing) = mpsc::channel(4);
        Self {
            frames: outgoing,
            _place: Some(RelayPlace::new(&peers, pipe)),
            side: Side::Host {
                peers,
                paths,
                key: viewer_key,
                pipe,
                own,
                frames,
                answering: None,
            },
        }
    }

    pub(in super::super) async fn next(&mut self) -> Option<Frame> {
        self.frames.recv().await
    }

    pub(in super::super) fn heard(&mut self, frame: Frame) {
        match (&mut self.side, frame) {
            (Side::Viewer { answers, .. }, Frame::PathAnswer { addresses }) => {
                drop(answers.send(addresses));
            }
            #[cfg(feature = "host")]
            (
                Side::Host {
                    peers,
                    paths,
                    key,
                    pipe,
                    own,
                    frames,
                    answering,
                },
                Frame::PathOffer { addresses },
            ) => {
                let answer = answer(
                    Arc::clone(peers),
                    paths.clone(),
                    (key.clone(), *pipe, *own),
                    addresses,
                    frames.clone(),
                );
                *answering = Some(AbortOnDropHandle::new(tokio::spawn(answer)));
            }
            _ => {}
        }
    }
}

async fn look(
    peers: Arc<Peers>,
    mut paths: Paths,
    (host_key, pipe, own, link): (Vec<u8>, Uuid, bool, Arc<Link>),
    frames: mpsc::Sender<Frame>,
    mut answers: watch::Receiver<Vec<SocketAddr>>,
) {
    let mut failures = 0_u32;
    let mut changes = peers.changes();
    loop {
        let relays = peers.relays();
        if !own && !relays {
            return;
        }
        let find = async {
            let addresses = if own {
                peers.addresses().await
            } else {
                Vec::new()
            };
            answers.mark_unchanged();
            if addresses.is_empty() && !relays {
                return std::future::pending().await;
            }
            if relays {
                link.relay(pipe);
            }
            frames
                .send(Frame::PathOffer { addresses })
                .await
                .map_err(|_| Error::Closed)?;
            let theirs = match tokio::time::timeout(ANSWER_WAIT, answers.changed()).await {
                Ok(Err(_)) => return Err(Error::Closed),
                Ok(Ok(())) if own => answers.borrow_and_update().clone(),
                // Another person's host does not learn this device's address, whatever it answers.
                Ok(Ok(())) | Err(_) => Vec::new(),
            };
            if theirs.is_empty() && !relays {
                return Ok(None);
            }
            Ok(peers.reach(&host_key, &theirs, pipe).await)
        };
        let reached = tokio::select! {
            biased;
            change = changes.changed() => {
                if change.is_err() { return; }
                failures = 0;
                continue;
            }
            result = find => match result {
                Ok(Some(lane)) => paths.attach(lane) && paths.went_direct().await,
                Ok(None) => false,
                Err(_) => return,
            }
        };
        if reached {
            tracing::info!("a terminal connection went straight to its computer");
            let straight = tokio::time::Instant::now();
            if !paths.back_on_relay().await {
                return;
            }
            tracing::info!("a terminal connection went back to the relay");
            failures = if straight.elapsed() >= STABLE_CONNECTION {
                0
            } else {
                failures.saturating_add(1)
            };
        } else {
            failures = failures.saturating_add(1);
        }
        let pause = match failures {
            0 => Duration::from_secs(5),
            1 => Duration::from_secs(30),
            2 => Duration::from_mins(2),
            _ => Duration::from_mins(10),
        };
        tokio::select! {
            () = tokio::time::sleep(pause) => {}
            Ok(()) = changes.changed() => failures = 0,
            Ok(()) = answers.changed(), if own && !reached && failures == 1 => {}
        }
    }
}

#[cfg(feature = "host")]
async fn answer(
    peers: Arc<Peers>,
    paths: Paths,
    (viewer_key, pipe, own): (Vec<u8>, Uuid, bool),
    theirs: Vec<SocketAddr>,
    frames: mpsc::Sender<Frame>,
) {
    let (ours, theirs) = if own {
        (peers.addresses().await, theirs)
    } else {
        (Vec::new(), Vec::new())
    };
    let expected = peers.expect(&viewer_key, pipe);
    if frames
        .send(Frame::PathAnswer { addresses: ours })
        .await
        .is_err()
    {
        return;
    }
    if let Some(lane) = expected.meet(&theirs).await {
        paths.attach(lane);
    }
}
