//! A stream of sound to the speech service, which outlives lost connections.

use std::{collections::VecDeque, time::Duration};

use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout, timeout_at},
};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;

use super::{
    Client, Frame, MICROPHONE_RATE, Result, STT, Socket, close, failure, unavailable,
    words::{Token, Words},
};

const IDLE: Duration = Duration::from_secs(20);
const PING: Duration = Duration::from_secs(IDLE.as_secs() / 4);
const MAX_BACKLOG: usize = MICROPHONE_RATE as usize * 2 * 22 + 64 * 1024;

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

struct Outgoing {
    input: mpsc::Receiver<Input>,
    waiting: VecDeque<Message>,
    bytes: usize,
    confirmed: u64,
    written: u64,
    finish_by: Option<Instant>,
}

impl Outgoing {
    fn new(input: mpsc::Receiver<Input>) -> Self {
        Self {
            input,
            waiting: VecDeque::new(),
            bytes: 0,
            confirmed: 0,
            written: 0,
            finish_by: None,
        }
    }

    async fn collect(&mut self) -> Result<()> {
        let message = match self.input.recv().await.ok_or(crate::Error::Stopped)? {
            Input::Audio(data) => Message::binary(data),
            Input::Flush => Message::text(r#"{"type":"finalize"}"#),
            Input::Finish => {
                // Keepalives and resumed connections must not extend the wait for final words.
                self.finish_by = Some(Instant::now() + IDLE);
                Message::text("")
            }
            #[cfg(feature = "phone")]
            Input::Agent { text, end } => Message::text(
                json!({"type":"agent_text","text":text,"end_of_segment":end}).to_string(),
            ),
        };
        if self.bytes + message.len() > MAX_BACKLOG || self.waiting.len() >= 2048 {
            return Err(unavailable());
        }
        self.bytes += message.len();
        self.waiting.push_back(message);
        Ok(())
    }

    // Keep draining the microphone during TLS, stalled writes and network changes.
    async fn during<F: Future>(&mut self, operation: F) -> Result<F::Output> {
        tokio::pin!(operation);
        loop {
            if let Some(deadline) = self.finish_by {
                return timeout_at(deadline, operation)
                    .await
                    .map_err(|_| unavailable());
            }
            tokio::select! {
                biased;
                result = &mut operation => return Ok(result),
                result = self.collect() => result?,
            }
        }
    }

    async fn next(&mut self) -> Result<Message> {
        let index = (self.written - self.confirmed) as usize;
        if index == self.waiting.len() {
            if let Some(deadline) = self.finish_by {
                sleep_until(deadline).await;
                return Err(unavailable());
            }
            self.collect().await?;
        }
        self.written += 1;
        Ok(self.waiting[index].clone())
    }

    fn finish_sent(&self) -> bool {
        self.finish_by.is_some() && self.written - self.confirmed == self.waiting.len() as u64
    }

    fn acknowledge(&mut self, through: u64) -> Result<()> {
        if !(self.confirmed..=self.written).contains(&through) {
            return Err(unavailable());
        }
        for message in self.waiting.drain(..(through - self.confirmed) as usize) {
            self.bytes -= message.len();
        }
        self.confirmed = through;
        Ok(())
    }

    fn resume(&mut self, through: u64) -> Result<()> {
        self.acknowledge(through)?;
        self.written = through;
        Ok(())
    }
}

#[derive(Default)]
struct Reconnect {
    token: String,
    url: String,
    sequence: u64,
}

impl Reconnect {
    fn accept(&mut self, seq: Option<u64>) -> Result<bool> {
        match seq {
            None if self.token.is_empty() => Ok(true),
            Some(seq) if seq <= self.sequence => Ok(false),
            Some(seq) if seq == self.sequence + 1 => {
                self.sequence = seq;
                Ok(true)
            }
            _ => Err(unavailable()),
        }
    }

    fn offer(&mut self, endpoint: &str, token: String, url: String) -> Result<()> {
        // Preserve the opaque query verbatim, but never forward a key outside its project region.
        let suffix = url.strip_prefix(endpoint).ok_or_else(unavailable)?;
        if !self.token.is_empty()
            || token.is_empty()
            || token.len() > 8192
            || url.len() > 8192
            || !(suffix.is_empty() || suffix.starts_with('?'))
            || suffix.contains('#')
        {
            return Err(unavailable());
        }
        self.url = url;
        self.token = token;
        Ok(())
    }

    async fn attempt(&self, client: &Client) -> Result<Option<(Socket, Response)>> {
        let Ok(mut socket) = client.connect(&self.url).await else {
            return Ok(None);
        };
        let request =
            json!({"type":"reconnect","reconnect_token":self.token,"last_seq":self.sequence});
        if socket
            .send(Message::text(request.to_string()))
            .await
            .is_err()
        {
            return Ok(None);
        }
        loop {
            match socket.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Text(text))) => {
                    let response = response(&text)?;
                    if response.kind != "reconnected"
                        || response.reconnect_token.is_empty()
                        || response.reconnect_token.len() > 8192
                        || response.last_request.is_none()
                    {
                        return Err(unavailable());
                    }
                    return Ok(Some((socket, response)));
                }
                _ => return Ok(None),
            }
        }
    }

    async fn resume(&mut self, client: &Client, expires: Instant) -> Result<(Socket, u64)> {
        if self.token.is_empty() {
            return Err(unavailable());
        }
        while Instant::now() < expires {
            let deadline = expires.min(Instant::now() + PING);
            if let Ok(answer) = timeout_at(deadline, self.attempt(client)).await
                && let Some((socket, reply)) = answer?
            {
                self.token = reply.reconnect_token;
                return Ok((socket, reply.last_request.ok_or_else(unavailable)?));
            }
            sleep_until(expires.min(Instant::now() + Duration::from_millis(500))).await;
        }
        Err(unavailable())
    }
}

fn response(text: &str) -> Result<Response> {
    let response: Response = serde_json::from_str(text).map_err(|_| unavailable())?;
    if let Some(code) = response.error_code {
        return Err(failure(code, &response.error_type));
    }
    Ok(response)
}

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
    let mut socket = tokio::select! {
        biased;
        () = cancel.cancelled() => return Err(crate::Error::Stopped),
        connected = outgoing.during(client.connect(&endpoint)) => Some(connected??),
    };
    let stream = transcribe(
        &client,
        mode,
        &languages,
        &mut socket,
        &mut outgoing,
        &mut output,
    );
    let result = tokio::select! {
        biased;
        () = cancel.cancelled() => Err(crate::Error::Stopped),
        result = stream => result,
    };
    if let Some(mut socket) = socket {
        close(&mut socket).await;
    }
    result
}

async fn transcribe(
    client: &Client,
    mode: Recognition,
    languages: &[String],
    connection: &mut Option<Socket>,
    outgoing: &mut Outgoing,
    output: &mut impl FnMut(Frame) -> Result<()>,
) -> Result<()> {
    let mut state = Reconnect::default();
    let mut words = Words::default();
    let mut ready = false;
    let mut confirmed_at = Instant::now();
    let mut deadline = confirmed_at + super::CONNECT;
    let mut ping_id = 0u64;
    let mut pending = None;
    let start = Message::text(mode.configuration(languages).to_string());
    let socket = connection.as_mut().ok_or_else(unavailable)?;
    outgoing
        .during(timeout(PING, socket.send(start)))
        .await?
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())?;
    loop {
        let socket = connection.as_mut().ok_or_else(unavailable)?;
        if outgoing.finish_by.is_some_and(|at| at <= Instant::now()) {
            return Err(unavailable());
        }
        let message = tokio::select! {
            () = sleep_until(deadline) => {
                if ready && pending.is_none() {
                    ping_id += 1;
                    let ping = Message::text(json!({"type":"ping","id":ping_id}).to_string());
                    pending = Some((ping_id, outgoing.written));
                    deadline = Instant::now() + PING;
                    if matches!(outgoing.during(timeout_at(deadline, socket.send(ping))).await?, Ok(Ok(()))) {
                        continue;
                    }
                }
                None
            }
            incoming = socket.next() => incoming.and_then(std::result::Result::ok),
            message = outgoing.next() => {
                let write_until = deadline.min(Instant::now() + PING);
                if matches!(outgoing.during(timeout_at(write_until, socket.send(message?))).await?, Ok(Ok(()))) {
                    continue;
                }
                None
            }
        };
        let text = match message {
            Some(Message::Text(text)) => text,
            Some(Message::Close(_)) | None => {
                // A normal close here would tell Soniox to discard the reconnectable stream.
                drop(connection.take());
                let (new, through) = outgoing
                    .during(state.resume(client, confirmed_at + IDLE))
                    .await??;
                *connection = Some(new);
                outgoing.resume(through)?;
                pending = None;
                confirmed_at = Instant::now();
                deadline = confirmed_at + PING;
                continue;
            }
            _ => continue,
        };
        let response = response(&text)?;
        if !ready {
            ready = true;
            confirmed_at = Instant::now();
            deadline = confirmed_at + PING;
        }
        match response.kind.as_str() {
            "reconnect" => {
                state.offer(
                    &client.stt_url(),
                    response.reconnect_token,
                    response.reconnect_url,
                )?;
                continue;
            }
            "pong" => {
                if let Some((id, through)) = pending
                    && response.id == Some(id)
                {
                    outgoing.acknowledge(through)?;
                    confirmed_at = Instant::now();
                    pending = None;
                }
                continue;
            }
            _ => {}
        }
        if !state.accept(response.seq)? {
            continue;
        }
        let finished = response.finished;
        match mode {
            Recognition::Meeting { .. } => words.meeting(response, output)?,
            _ => words.dictation(response.tokens, output)?,
        }
        if finished {
            return if outgoing.finish_sent() {
                Ok(())
            } else {
                Err(unavailable())
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reconnect_replays_only_missing_audio_and_controls_including_the_stop_frame() {
        let (input, audio) = mpsc::channel(4);
        let mut queue = Outgoing::new(audio);
        input.try_send(Input::Audio(vec![1, 2])).unwrap();
        input.try_send(Input::Flush).unwrap();
        input.try_send(Input::Audio(vec![3, 4])).unwrap();
        input.try_send(Input::Finish).unwrap();
        let _first = queue.next().await.unwrap();
        queue.acknowledge(1).unwrap();
        let flush = queue.next().await.unwrap();
        let audio = queue.next().await.unwrap();
        queue.collect().await.unwrap();
        assert!(!queue.finish_sent());
        assert!(queue.resume(0).is_err());
        assert!(queue.resume(4).is_err());
        queue.resume(1).unwrap();
        assert_eq!(queue.next().await.unwrap(), flush);
        assert_eq!(queue.next().await.unwrap(), audio);
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.resume(3).unwrap();
        assert!(!queue.finish_sent());
        assert_eq!(queue.next().await.unwrap(), Message::text(""));
        queue.acknowledge(4).unwrap();
        assert!(queue.finish_sent());
        assert!(queue.waiting.is_empty());
    }

    #[test]
    fn reconnect_is_bound_to_the_original_region_and_one_continuous_transcript() {
        let mut state = Reconnect::default();
        let endpoint = "wss://stt-rt.eu.soniox.com/transcribe-websocket";
        for url in [
            "wss://stt-rt.soniox.com/transcribe-websocket?reconnect=true",
            "wss://stt-rt.eu.soniox.com@other.invalid/transcribe-websocket",
            "wss://stt-rt.eu.soniox.com/transcribe-websocket/other",
        ] {
            assert!(state.offer(endpoint, "ticket".into(), url.into()).is_err());
        }
        state
            .offer(
                endpoint,
                "ticket".into(),
                format!("{endpoint}?reconnect=true&r=a%2Fb"),
            )
            .unwrap();
        assert!(state.accept(Some(1)).unwrap());
        assert!(!state.accept(Some(1)).unwrap());
        assert!(state.accept(Some(3)).is_err());
        assert!(state.accept(None).is_err());
        assert!(state.accept(Some(2)).unwrap());
    }
}
