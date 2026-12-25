//! A stream of sound to the speech service, which outlives lost connections.

use std::time::Duration;

use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout_at},
};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

mod outgoing;
mod reconnect;

use outgoing::Outgoing;
use reconnect::Reconnect;

use super::{
    Client, Frame, MICROPHONE_RATE, Result, STT, Socket, close, failure, unavailable,
    words::{Token, Words},
};

const IDLE: Duration = Duration::from_secs(20);
const PING: Duration = Duration::from_secs(IDLE.as_secs() / 4);

pub(crate) enum Input {
    Audio(Vec<u8>),
    #[cfg(feature = "phone")]
    Agent {
        text: String,
        end: bool,
    },
    Flush,
    Finish,
}

#[derive(Clone, Copy)]
pub(crate) enum Recognition {
    Dictation,
    Meeting {
        speakers: bool,
    },
    #[cfg(feature = "phone")]
    Talk,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Response {
    #[serde(rename = "type")]
    pub kind: String,
    pub error_code: Option<u16>,
    pub error_type: String,
    pub tokens: Vec<Token>,
    pub final_audio_proc_ms: u32,
    pub finished: bool,
    pub id: Option<u64>,
    pub seq: Option<u64>,
    pub reconnect_token: String,
    pub reconnect_url: String,
    pub last_request: Option<u64>,
}

pub(crate) fn hints(languages: &[String]) -> Vec<String> {
    const SUPPORTED: &str = "af sq ar az eu be bn bs bg ca zh hr cs da nl en et fi fr gl de el gu he hi hu is id it ja kn kk ko lv lt mk ms ml mr no fa pl pt pa ro ru sr sk sl es su sw sv tl ta te th tr uk ur uz vi cy";
    let mut hints = Vec::new();
    for language in languages.iter().take(10) {
        let code = language
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if SUPPORTED
            .split_ascii_whitespace()
            .any(|known| known == code)
            && !hints.contains(&code)
        {
            hints.push(code);
        }
    }
    hints
}

impl Recognition {
    fn configuration(self, languages: &[String]) -> Value {
        let mut config = json!({
            "model": STT, "audio_format":"pcm_s16le", "sample_rate":MICROPHONE_RATE, "num_channels":1,
            "enable_language_identification":true, "enable_reconnect":true,
            "context":{"terms":["Kodosi","Dosi"]},
        });
        let hints = hints(languages);
        if !hints.is_empty() {
            config["language_hints"] = json!(hints);
        }
        match self {
            Self::Dictation => {}
            Self::Meeting { speakers } => {
                config["enable_speaker_diarization"] = speakers.into();
            }
            #[cfg(feature = "phone")]
            Self::Talk => {
                config["enable_endpoint_detection"] = true.into();
                config["endpoint_latency_adjustment_level"] = 2.into();
                config["endpoint_sensitivity"] = 0.3.into();
                config["max_endpoint_delay_ms"] = json!(super::ENDPOINT_DELAY.as_millis());
                config["enable_agent_text_input"] = true.into();
            }
        }
        config
    }
}

fn response(text: &str) -> Result<Response> {
    let response: Response = serde_json::from_str(text).map_err(|_| unavailable())?;
    if let Some(code) = response.error_code {
        return Err(failure(code, &response.error_type));
    }
    Ok(response)
}

/// Recognizes what comes in until its end. `output` gets the words.
pub(crate) async fn listen(
    client: Client,
    mode: Recognition,
    languages: Vec<String>,
    input: mpsc::Receiver<Input>,
    cancel: &CancellationToken,
    mut output: impl FnMut(Frame) -> Result<()>,
) -> Result<()> {
    let endpoint = client.stt_url();
    let mut outgoing = Outgoing::new(input);
    let socket = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(crate::Error::Stopped),
        connected = outgoing.during(client.connect(&endpoint)) => connected??,
    };
    let mut stream = Stream::new(client, socket, outgoing);
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(crate::Error::Stopped),
        result = stream.transcribe(mode, &languages, &mut output) => result,
    };
    if let Some(mut socket) = stream.socket {
        close(&mut socket).await;
    }
    result
}

/// One recognition, over as many connections as it takes.
struct Stream {
    client: Client,
    socket: Option<Socket>,
    outgoing: Outgoing,
    reconnect: Reconnect,
    /// The service answered on this connection.
    ready: bool,
    /// When the service showed last that it has what went out.
    confirmed_at: Instant,
    /// When the next ping is due, or when the connection counts as lost without an answer.
    deadline: Instant,
    pings: u64,
    /// The ping that waits for its answer, and how much had gone out before it.
    ping: Option<(u64, u64)>,
}

impl Stream {
    fn new(client: Client, socket: Socket, outgoing: Outgoing) -> Self {
        let now = Instant::now();
        Self {
            client,
            socket: Some(socket),
            outgoing,
            reconnect: Reconnect::default(),
            ready: false,
            confirmed_at: now,
            deadline: now + super::CONNECT,
            pings: 0,
            ping: None,
        }
    }

    async fn transcribe(
        &mut self,
        mode: Recognition,
        languages: &[String],
        output: &mut impl FnMut(Frame) -> Result<()>,
    ) -> Result<()> {
        let mut words = Words::default();
        let start = Message::text(mode.configuration(languages).to_string());
        if !self.send(start, Instant::now() + PING).await? {
            return Err(unavailable());
        }
        loop {
            let response = match self.next().await? {
                Some(Message::Text(text)) => self.read(&text)?,
                Some(Message::Close(_)) | None => {
                    self.renew().await?;
                    None
                }
                Some(_) => None,
            };
            let Some(response) = response else {
                continue;
            };
            let finished = response.finished;
            match mode {
                Recognition::Meeting { .. } => words.meeting(response, output)?,
                _ => words.dictation(response.tokens, output)?,
            }
            if finished {
                return if self.outgoing.finish_sent() {
                    Ok(())
                } else {
                    Err(unavailable())
                };
            }
        }
    }

    /// The next message of the service, while the sound goes out. None when the connection is lost.
    async fn next(&mut self) -> Result<Option<Message>> {
        loop {
            let socket = self.socket.as_mut().ok_or_else(unavailable)?;
            if self
                .outgoing
                .finish_by
                .is_some_and(|at| at <= Instant::now())
            {
                return Err(unavailable());
            }
            let message = tokio::select! {
                () = sleep_until(self.deadline) => {
                    if !self.ready || self.ping.is_some() {
                        return Ok(None);
                    }
                    self.pings += 1;
                    self.ping = Some((self.pings, self.outgoing.written));
                    self.deadline = Instant::now() + PING;
                    Message::text(json!({"type":"ping","id":self.pings}).to_string())
                }
                incoming = socket.next() => return Ok(incoming.and_then(std::result::Result::ok)),
                message = self.outgoing.next() => message?,
            };
            let until = self.deadline.min(Instant::now() + PING);
            if !self.send(message, until).await? {
                return Ok(None);
            }
        }
    }

    /// Sends a message, and says whether it went out in time.
    async fn send(&mut self, message: Message, until: Instant) -> Result<bool> {
        let socket = self.socket.as_mut().ok_or_else(unavailable)?;
        let sent = timeout_at(until, socket.send(message));
        Ok(matches!(self.outgoing.during(sent).await?, Ok(Ok(()))))
    }

    /// Goes on over a new connection, with what the service did not get yet.
    async fn renew(&mut self) -> Result<()> {
        // A normal close here would tell Soniox to discard the reconnectable stream.
        drop(self.socket.take());
        let resumed = self
            .reconnect
            .resume(&self.client, self.confirmed_at + IDLE);
        let (socket, through) = self.outgoing.during(resumed).await??;
        self.socket = Some(socket);
        self.outgoing.resume(through)?;
        self.ping = None;
        self.answered();
        Ok(())
    }

    fn answered(&mut self) {
        self.confirmed_at = Instant::now();
        self.deadline = self.confirmed_at + PING;
    }

    /// Reads an answer of the service. None when it is about the connection, or known already.
    fn read(&mut self, text: &str) -> Result<Option<Response>> {
        let response = response(text)?;
        if !self.ready {
            self.ready = true;
            self.answered();
        }
        match response.kind.as_str() {
            "reconnect" => {
                let endpoint = self.client.stt_url();
                let (token, url) = (response.reconnect_token, response.reconnect_url);
                self.reconnect.offer(&endpoint, token, url)?;
                Ok(None)
            }
            "pong" => {
                if let Some((id, through)) = self.ping
                    && response.id == Some(id)
                {
                    self.outgoing.acknowledge(through)?;
                    self.confirmed_at = Instant::now();
                    self.ping = None;
                }
                Ok(None)
            }
            _ => Ok(self.reconnect.accept(response.seq)?.then_some(response)),
        }
    }
}
