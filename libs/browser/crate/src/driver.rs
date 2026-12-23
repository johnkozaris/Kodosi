mod view;

use std::{
    collections::VecDeque,
    io,
    net::Ipv4Addr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use futures_util::{SinkExt as _, StreamExt as _};
use serde_json::json;
use tokio::{
    net::{TcpListener, TcpStream},
    sync::watch,
    task::{AbortHandle, JoinSet},
};
use tokio_tungstenite::tungstenite::{Message, handshake::server::Request};

use crate::{engine::Engine, link::ToEngine, socket, window::Dialogs};
use view::{Ask, Tell, View, answer_in, failure};

const MOST_DRIVERS: usize = 8;
const MOST_OPENING: usize = 8;
const PATH: &str = "/devtools/browser";

/// The token travels in the `Authorization` header because drivers often log URLs.
#[derive(Clone)]
pub struct Driver {
    address: String,
    authorization: String,
    attached: Arc<AtomicBool>,
}

impl Driver {
    pub fn address(&self) -> &str {
        &self.address
    }

    pub fn authorization(&self) -> &str {
        &self.authorization
    }

    /// Whether a program drives the window now.
    pub fn is_attached(&self) -> bool {
        self.attached.load(Ordering::Relaxed)
    }
}

pub(crate) struct Listener {
    tcp: TcpListener,
    driver: Driver,
}

impl Listener {
    pub(crate) fn bind() -> io::Result<Self> {
        let tcp = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        tcp.set_nonblocking(true)?;
        let port = tcp.local_addr()?.port();
        Ok(Self {
            tcp: TcpListener::from_std(tcp)?,
            driver: Driver {
                address: format!("ws://127.0.0.1:{port}{PATH}"),
                authorization: format!("Bearer {}", socket::token()?),
                attached: Arc::default(),
            },
        })
    }

    pub(crate) fn serve(
        self,
        engine: Arc<Engine>,
        window: i64,
        mut ended: watch::Receiver<Option<crate::WindowEnd>>,
        dialogs: Dialogs,
    ) -> Driver {
        let Self { tcp, driver } = self;
        let authorization = driver.authorization.clone();
        let attached = Arc::clone(&driver.attached);
        tokio::spawn(async move {
            let mut drivers = JoinSet::new();
            let mut started: VecDeque<AbortHandle> = VecDeque::new();
            loop {
                tokio::select! {
                    stream = accept(&tcp) => {
                        if started.len() == MOST_DRIVERS
                            && let Some(oldest) = started.pop_front()
                        {
                            oldest.abort();
                        }
                        started.push_back(drivers.spawn(serve(stream, Arc::clone(&engine), window, authorization.clone(), dialogs.clone())));
                    }
                    Some(_) = drivers.join_next(), if !drivers.is_empty() => {
                        started.retain(|driver| !driver.is_finished());
                    }
                    _ = ended.wait_for(Option::is_some) => break,
                }
                attached.store(!drivers.is_empty(), Ordering::Relaxed);
            }
        });
        driver
    }
}

async fn accept(tcp: &TcpListener) -> TcpStream {
    loop {
        match tcp.accept().await {
            Ok((stream, _)) => return stream,
            Err(problem) => {
                tracing::warn!(%problem, "the driver port of a window took no connection");
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn serve(
    stream: TcpStream,
    engine: Arc<Engine>,
    window: i64,
    authorization: String,
    mut dialogs: Dialogs,
) {
    let admission = socket::Admission {
        admits: |request: &Request| {
            request.uri().path() == PATH && socket::authorized(request, &authorization)
        },
    };
    let Ok(driver) = tokio_tungstenite::accept_hdr_async(stream, admission).await else {
        return;
    };
    let Ok(mut browser) = engine.devtools.session().await else {
        return;
    };
    let (mut to_driver, mut from_driver) = driver.split();
    let mut placed = engine.placed();
    let mut opening = JoinSet::new();
    let mut view = View::new(window);
    let place = |target: &str| engine.window_of(target);
    loop {
        let mut out: Vec<Message> = Vec::new();
        tokio::select! {
            message = from_driver.next() => {
                let Some(Ok(message)) = message else { break };
                let Message::Text(text) = message else {
                    if message.is_close() {
                        break;
                    }
                    continue;
                };
                match view.ask(&text, place) {
                    Ask::Pass => {
                        if !browser.send(&text).await {
                            break;
                        }
                    }
                    Ask::Show(target) => {
                        if let Some(tab) = engine.tab_of(&target) {
                            engine.command(ToEngine::Activate { tab });
                        }
                        if !browser.send(&text).await {
                            break;
                        }
                    }
                    Ask::Answer(answer) => out.push(Message::text(answer)),
                    Ask::Dialog { target, accept, text, id, session } => {
                        let sent = match engine.tab_of(&target) {
                            Some(tab) if dialogs.shows(tab) => {
                                dialogs.answer_tab(tab, accept, text).await
                            }
                            Some(tab) => {
                                engine.command(ToEngine::Dialog { tab, id: None, accept, text });
                                true
                            }
                            None => false,
                        };
                        let reply = if sent {
                            answer_in(id, &session, &json!({}))
                        } else {
                            failure(id, Some(&session), "The tab could not take the dialog answer.")
                        };
                        out.push(Message::text(reply));
                    }
                    Ask::Open { id, address } => {
                        if opening.len() == MOST_OPENING {
                            out.push(Message::text(failure(id, None, "Too many tabs are opening.")));
                        } else {
                            let (engine, ask) = (Arc::clone(&engine), engine.open_tab(window, &address));
                            opening.spawn(async move { (id, engine.opened(ask).await) });
                        }
                    }
                }
            }
            text = browser.next() => {
                let Some(text) = text else { break };
                let now = Instant::now();
                out.extend(view.release(place, now).into_iter().map(Message::text));
                match view.tell(&text, place, || engine.active_target(window), now) {
                    Tell::Pass => out.push(Message::text(text)),
                    Tell::Changed(changed) => out.push(Message::text(changed)),
                    Tell::Drop => {}
                }
            }
            changed = placed.changed() => {
                if changed.is_err() {
                    break;
                }
                out.extend(view.release(place, Instant::now()).into_iter().map(Message::text));
            }
            Some(opened) = opening.join_next(), if !opening.is_empty() => {
                let Ok((id, target)) = opened else { continue };
                out.push(Message::text(view.opened(id, target)));
                out.extend(view.release(place, Instant::now()).into_iter().map(Message::text));
            }
        }
        for message in out {
            if to_driver.send(message).await.is_err() {
                return;
            }
        }
    }
}
