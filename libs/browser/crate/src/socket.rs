use std::{fmt::Write as _, io, path::Path, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::mpsc,
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        Message,
        handshake::server::{Callback, ErrorResponse, Request, Response},
        http::{
            StatusCode,
            header::{AUTHORIZATION, ORIGIN},
        },
        protocol::WebSocketConfig,
    },
};

use crate::{
    Error,
    link::{Address, EncodedFrame, EncodedSound, FromEngine, MOST_DEVTOOLS, ToEngine},
};

const CONNECT_LIMIT: Duration = Duration::from_secs(30);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Report {
    Said(FromEngine),
    Frame(EncodedFrame),
    Sound(EncodedSound, std::time::Instant),
}

pub(crate) type Connection = WebSocketStream<TcpStream>;

pub(crate) struct Socket {
    listener: TcpListener,
    pub address: Address,
}

impl Socket {
    pub(crate) async fn open() -> Result<Self, Error> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            address: Address {
                port,
                token: token()?,
            },
        })
    }

    pub(crate) async fn write_address(&self, file: &Path) -> Result<(), Error> {
        let text = serde_json::to_vec(&self.address).map_err(io::Error::other)?;
        let mut options = tokio::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut written = options.open(file).await?;
        tokio::io::AsyncWriteExt::write_all(&mut written, &text).await?;
        tokio::io::AsyncWriteExt::flush(&mut written).await?;
        Ok(())
    }

    /// The engine opens two connections: one for its reports and pictures, and one for Chromium's DevTools.
    pub(crate) async fn connected(self) -> Result<(Connection, Connection), Error> {
        let paths = [self.address.path(), self.address.devtools_path()];
        let config = WebSocketConfig::default()
            .max_message_size(Some(MOST_DEVTOOLS))
            .max_frame_size(Some(MOST_DEVTOOLS));
        let connected = async {
            let (mut link, mut devtools) = (None, None);
            loop {
                let (stream, _) = self.listener.accept().await?;
                let free = [link.is_none(), devtools.is_none()];
                let mut wanted = None;
                let admission = Admission {
                    admits: |request: &Request| {
                        wanted = (0..paths.len())
                            .find(|at| free[*at] && request.uri().path() == paths[*at]);
                        wanted.is_some()
                    },
                };
                let handshake = tokio_tungstenite::accept_hdr_async_with_config(
                    stream,
                    admission,
                    Some(config),
                );
                let Ok(Ok(socket)) = tokio::time::timeout(HANDSHAKE_LIMIT, handshake).await else {
                    continue;
                };
                if wanted == Some(0) {
                    link = Some(socket);
                } else {
                    devtools = Some(socket);
                }
                match (link.take(), devtools.take()) {
                    (Some(link), Some(devtools)) => return Ok::<_, Error>((link, devtools)),
                    (first, second) => (link, devtools) = (first, second),
                }
            }
        };
        tokio::time::timeout(CONNECT_LIMIT, connected)
            .await
            .map_err(|_| Error::Engine("the browser did not connect".to_owned()))?
    }

    pub(crate) async fn carry(
        socket: Connection,
        mut commands: mpsc::Receiver<ToEngine>,
        reports: mpsc::Sender<Report>,
    ) {
        let (mut sink, mut source) = socket.split();
        loop {
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { return };
                    let Ok(text) = serde_json::to_string(&command) else {
                        continue;
                    };
                    if sink.send(Message::text(text)).await.is_err() {
                        return;
                    }
                }
                message = source.next() => {
                    let report = match message {
                        Some(Ok(Message::Binary(body))) => {
                            if let Some(sound) = EncodedSound::from_message(&body) {
                                if reports.capacity() > reports.max_capacity() / 2 {
                                    drop(reports.try_send(Report::Sound(sound, std::time::Instant::now())));
                                }
                                continue;
                            }
                            EncodedFrame::from_message(&body).map(Report::Frame)
                        }
                        Some(Ok(Message::Text(text))) => serde_json::from_str(&text).ok().map(Report::Said),
                        Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                        Some(Ok(_)) => None,
                    };
                    if let Some(report) = report
                        && reports.send(report).await.is_err()
                    {
                        return;
                    }
                }
            }
        }
    }
}

/// Browsers send `Origin` with every WebSocket request, so refusing it keeps web pages out.
pub(crate) struct Admission<Admits> {
    pub(crate) admits: Admits,
}

impl<Admits: FnOnce(&Request) -> bool> Callback for Admission<Admits> {
    fn on_request(self, request: &Request, response: Response) -> Result<Response, ErrorResponse> {
        if !request.headers().contains_key(ORIGIN) && (self.admits)(request) {
            Ok(response)
        } else {
            let mut refused = ErrorResponse::new(None);
            *refused.status_mut() = StatusCode::FORBIDDEN;
            Err(refused)
        }
    }
}

pub(crate) fn authorized(request: &Request, authorization: &str) -> bool {
    request
        .headers()
        .get(AUTHORIZATION)
        .is_some_and(|shown| shown == authorization)
}

pub(crate) fn token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    let mut text = String::with_capacity(64);
    for byte in bytes {
        write!(text, "{byte:02x}").map_err(io::Error::other)?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use bytes::Bytes;
    use stream::{Codec, Encoded, FrameKind};

    use super::*;

    #[tokio::test]
    async fn only_the_engine_with_the_token_connects_and_only_once() {
        let socket = Socket::open().await.unwrap();
        let address = socket.address.clone();
        let connected = tokio::spawn(socket.connected());
        let connect = |path: String| {
            tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}{path}", address.port))
        };
        assert!(connect("/wrong".to_owned()).await.is_err());
        assert!(connect("/devtools".to_owned()).await.is_err());
        let (_devtools, _) = connect(address.devtools_path()).await.unwrap();
        assert!(connect(address.devtools_path()).await.is_err());
        let (mut engine, _) = connect(address.path()).await.unwrap();
        let (link, _devtools) = connected.await.unwrap().unwrap();
        assert!(connect(address.path()).await.is_err());

        let (commands, waiting) = mpsc::channel(1);
        let (reports, mut incoming) = mpsc::channel(1);
        let carried = tokio::spawn(Socket::carry(link, waiting, reports));
        engine
            .send(Message::text(r#"{"type":"copied","tab":1,"text":"word"}"#))
            .await
            .unwrap();
        assert!(matches!(
            incoming.recv().await,
            Some(Report::Said(FromEngine::Copied { tab: 1, .. }))
        ));
        let frame = EncodedFrame {
            window: 4,
            still: false,
            picture: Encoded {
                codec: Codec::Hevc,
                kind: FrameKind::Key,
                size: [800, 600],
                mark: Some(9),
                region: None,
                detail: Some(stream::detail::Update::reset(42, [800, 600])),
                data: Bytes::from_static(b"\0\0\0\x01x"),
            },
        };
        engine
            .send(Message::binary(frame.to_message()))
            .await
            .unwrap();
        assert_eq!(incoming.recv().await, Some(Report::Frame(frame)));

        commands.send(ToEngine::Quit).await.unwrap();
        let said = engine.next().await.unwrap().unwrap();
        assert_eq!(said, Message::text(r#"{"type":"quit"}"#));
        drop(commands);
        carried.await.unwrap();
    }

    #[test]
    fn a_web_page_is_refused_even_with_the_right_words() {
        let request = |authorization: Option<&str>, origin: Option<&str>| {
            let mut request = Request::builder().uri("/token");
            if let Some(authorization) = authorization {
                request = request.header(AUTHORIZATION, authorization);
            }
            if let Some(origin) = origin {
                request = request.header(ORIGIN, origin);
            }
            request.body(()).unwrap()
        };
        let admitted = |request: &Request| {
            Admission {
                admits: |request: &Request| authorized(request, "Bearer token"),
            }
            .on_request(request, Response::default())
            .is_ok()
        };
        assert!(admitted(&request(Some("Bearer token"), None)));
        assert!(!admitted(&request(
            Some("Bearer token"),
            Some("http://site.example")
        )));
        assert!(!admitted(&request(Some("Bearer 1"), None)));
        assert!(!admitted(&request(None, None)));
    }

    #[tokio::test]
    async fn the_address_file_is_private() {
        let folder = tempfile::tempdir().unwrap();
        let socket = Socket::open().await.unwrap();
        let file = folder.path().join("link.json");
        socket.write_address(&file).await.unwrap();
        let read: Address = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(read, socket.address);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
