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
    terminal_connections::{STABLE_CONNECTION, link::Link, peers::Peers},
};

const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// The device at the other end of a view.
#[derive(Clone)]
pub(in super::super) struct OtherEnd {
    pub(in super::super) key: Vec<u8>,
    pub(in super::super) pipe: Uuid,
    /// It is a device of the same person, so the two may tell each other their addresses.
    pub(in super::super) own: bool,
}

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
        viewer: OtherEnd,
        frames: mpsc::Sender<Frame>,
        answering: Option<AbortOnDropHandle<()>>,
    },
}

impl Finder {
    pub(in super::super) fn viewer(
        peers: Arc<Peers>,
        paths: Paths,
        host: OtherEnd,
        link: Arc<Link>,
    ) -> Self {
        let (frames, outgoing) = mpsc::channel(4);
        let (answers, answered) = watch::channel(Vec::new());
        let place = RelayPlace::new(&peers, host.pipe);
        let looking = tokio::spawn(look(peers, paths, host, link, frames, answered));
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
    pub(in super::super) fn host(peers: Arc<Peers>, paths: Paths, viewer: OtherEnd) -> Self {
        let (frames, outgoing) = mpsc::channel(4);
        Self {
            frames: outgoing,
            _place: Some(RelayPlace::new(&peers, viewer.pipe)),
            side: Side::Host {
                peers,
                paths,
                viewer,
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
                    viewer,
                    frames,
                    answering,
                },
                Frame::PathOffer { addresses },
            ) => {
                let answer = answer(
                    Arc::clone(peers),
                    paths.clone(),
                    viewer.clone(),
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
    host: OtherEnd,
    link: Arc<Link>,
    frames: mpsc::Sender<Frame>,
    mut answers: watch::Receiver<Vec<SocketAddr>>,
) {
    let mut failures = 0_u32;
    let mut changes = peers.changes();
    loop {
        let relays = peers.relays();
        if !host.own && !relays {
            return;
        }
        let find = async {
            let addresses = if host.own {
                peers.addresses().await
            } else {
                Vec::new()
            };
            answers.mark_unchanged();
            if addresses.is_empty() && !relays {
                return std::future::pending().await;
            }
            if relays {
                link.relay(host.pipe);
            }
            frames
                .send(Frame::PathOffer { addresses })
                .await
                .map_err(|_| Error::Closed)?;
            let theirs = match tokio::time::timeout(ANSWER_WAIT, answers.changed()).await {
                Ok(Err(_)) => return Err(Error::Closed),
                Ok(Ok(())) if host.own => answers.borrow_and_update().clone(),
                // Another person's host does not learn this device's address, whatever it answers.
                Ok(Ok(())) | Err(_) => Vec::new(),
            };
            if theirs.is_empty() && !relays {
                return Ok(None);
            }
            Ok(peers.reach(&host.key, &theirs, host.pipe).await)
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
            Ok(()) = answers.changed(), if host.own && !reached && failures == 1 => {}
        }
    }
}

#[cfg(feature = "host")]
async fn answer(
    peers: Arc<Peers>,
    paths: Paths,
    viewer: OtherEnd,
    theirs: Vec<SocketAddr>,
    frames: mpsc::Sender<Frame>,
) {
    let (ours, theirs) = if viewer.own {
        (peers.addresses().await, theirs)
    } else {
        (Vec::new(), Vec::new())
    };
    let expected = peers.expect(&viewer.key, viewer.pipe);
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
