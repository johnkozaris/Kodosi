use std::{borrow::Cow, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use bytes::Bytes;
use futures_util::{SinkExt as _, StreamExt as _};
use serde::Deserialize;
use serde_json::json;
use tokio::{
    sync::mpsc,
    time::{Instant, sleep_until, timeout},
};
use tokio_tungstenite::tungstenite::Message;
use uuid::Uuid;

use super::{Client, Emotion, Result, Socket, TTS, failure, language, unavailable};

const BYTES_PER_SECOND: usize = 24_000 * 2;
const PACKET: usize = BYTES_PER_SECOND * 80 / 1000;
const MAX_AUDIO: usize = 120 * BYTES_PER_SECOND;
const PLAYBACK_LEAD: Duration = Duration::from_millis(650);

#[derive(Default, Deserialize)]
#[serde(default)]
struct Reply {
    error_code: Option<u16>,
    error_type: String,
    stream_id: String,
    audio: Option<String>,
    audio_end: bool,
    terminated: bool,
    timestamps: Option<Alignment>,
}

#[derive(Deserialize)]
struct Alignment {
    characters: Vec<String>,
    character_start_times_seconds: Vec<f64>,
}

struct Packet {
    audio: Bytes,
    spoken: String,
}

pub(crate) struct Synthesis {
    socket: Socket,
    voice: String,
    active: Option<String>,
    cancelled: Option<String>,
    play_until: Instant,
}

impl Synthesis {
    pub(crate) async fn connect(client: &Client) -> Result<Self> {
        Ok(Self {
            socket: client.connect(&client.tts_url()).await?,
            voice: client.voice.clone(),
            active: None,
            cancelled: None,
            play_until: Instant::now(),
        })
    }

    #[cfg(feature = "talk")]
    pub(crate) async fn idle(&mut self) -> Result<bool> {
        match timeout(Duration::from_secs(24), self.reply()).await {
            Err(_) => Ok(self.send(json!({"keep_alive":true})).await.is_ok()),
            Ok(Ok(reply)) if let Some(code) = reply.error_code => {
                Err(failure(code, &reply.error_type))
            }
            _ => Ok(false),
        }
    }

    async fn send(&mut self, value: serde_json::Value) -> Result<()> {
        timeout(
            Duration::from_secs(5),
            self.socket.send(Message::text(value.to_string())),
        )
        .await
        .map_err(|_| unavailable())?
        .map_err(|_| unavailable())
    }

    async fn reply(&mut self) -> Result<Reply> {
        loop {
            let text = match self.socket.next().await {
                Some(Ok(Message::Text(text))) => text,
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return Err(unavailable()),
            };
            let reply: Reply = serde_json::from_str(&text).map_err(|_| unavailable())?;
            // A cancel and the server's terminal frame can cross on the wire.
            if self.cancelled.as_ref() == Some(&reply.stream_id)
                && reply.error_type == "invalid_stream_state"
            {
                self.cancelled = None;
                continue;
            }
            return Ok(reply);
        }
    }

    pub(crate) async fn cancel(&mut self) -> Result<()> {
        self.play_until = Instant::now();
        let Some(id) = self.active.take() else {
            return Ok(());
        };
        timeout(Duration::from_secs(1), async {
            self.send(json!({"stream_id":id,"cancel":true})).await?;
            loop {
                let reply = self.reply().await?;
                if reply.stream_id != id {
                    return Err(unavailable());
                }
                if reply.terminated {
                    self.cancelled = Some(id);
                    return Ok(());
                }
            }
        })
        .await
        .map_err(|_| unavailable())?
    }

    pub(crate) async fn close(&mut self) {
        drop(self.cancel().await);
        super::close(&mut self.socket).await;
    }

    async fn passage(
        &mut self,
        text: &str,
        language: &str,
        timed: bool,
        play: &mut impl FnMut(&[u8], String) -> Result<()>,
    ) -> Result<()> {
        let id = Uuid::now_v7().to_string();
        let start = json!({"stream_id":id,"model":TTS,"voice":self.voice,"language":language,
            "audio_format":"pcm_s16le","sample_rate":24000,"return_timestamps":timed});
        self.active = Some(id.clone());
        self.socket
            .feed(Message::text(start.to_string()))
            .await
            .map_err(|_| unavailable())?;
        self.send(json!({"stream_id":id,"text":text,"text_end":true}))
            .await?;

        // Read ahead without letting a fast server queue a whole answer on the device.
        let (send, mut packets) = mpsc::channel::<Packet>(48);
        let mut until = self.play_until;
        let playback = async {
            while let Some(packet) = packets.recv().await {
                let now = Instant::now();
                until = until.max(now);
                if until > now + PLAYBACK_LEAD {
                    sleep_until(until - PLAYBACK_LEAD).await;
                }
                play(&packet.audio, packet.spoken)?;
                until +=
                    Duration::from_secs_f64(packet.audio.len() as f64 / BYTES_PER_SECOND as f64);
            }
            Ok(())
        };
        tokio::try_join!(self.receive(&id, send), playback)?;
        self.play_until = until;
        Ok(())
    }

    async fn receive(&mut self, id: &str, send: mpsc::Sender<Packet>) -> Result<()> {
        let mut ended = false;
        let mut total = 0usize;
        let mut problem = None;
        loop {
            let wait = if problem.is_some() { 1 } else { 10 };
            let reply = timeout(Duration::from_secs(wait), self.reply())
                .await
                .map_err(|_| unavailable())
                .and_then(|r| r)
                .map_err(|e| problem.take().unwrap_or(e))?;
            if let Some(code) = reply.error_code {
                let error = failure(code, &reply.error_type);
                if reply.stream_id.is_empty() {
                    return Err(error);
                }
                problem = Some(error);
            }
            if reply.stream_id != id {
                return Err(unavailable());
            }
            if let Some(encoded) = reply.audio.filter(|a| !a.is_empty()) {
                let audio = Bytes::from(BASE64.decode(encoded).map_err(|_| unavailable())?);
                if ended
                    || problem.is_some()
                    || audio.len() % 2 != 0
                    || total + audio.len() > MAX_AUDIO
                {
                    return Err(unavailable());
                }
                total = enqueue(audio, total, reply.timestamps, &send).await?;
            }
            ended |= reply.audio_end;
            if reply.terminated {
                self.active = None;
                if let Some(error) = problem {
                    return Err(error);
                }
                return if ended && total > 0 {
                    Ok(())
                } else {
                    Err(unavailable())
                };
            }
        }
    }
}

async fn enqueue(
    audio: Bytes,
    mut total: usize,
    timestamps: Option<Alignment>,
    send: &mpsc::Sender<Packet>,
) -> Result<usize> {
    let mut character = 0;
    if timestamps
        .as_ref()
        .is_some_and(|t| t.characters.len() != t.character_start_times_seconds.len())
    {
        return Err(unavailable());
    }
    for offset in (0..audio.len()).step_by(PACKET) {
        let end = (offset + PACKET).min(audio.len());
        total += end - offset;
        let mut spoken = String::new();
        if let Some(times) = &timestamps {
            let through = total as f64 / BYTES_PER_SECOND as f64;
            while let Some(&start) = times.character_start_times_seconds.get(character) {
                if start > through && end < audio.len() {
                    break;
                }
                spoken.push_str(&times.characters[character]);
                character += 1;
            }
        }
        send.send(Packet {
            audio: audio.slice(offset..end),
            spoken,
        })
        .await
        .map_err(|_| unavailable())?;
    }
    Ok(total)
}

fn passage(text: &str, limit: usize) -> (&str, &str) {
    let mut split = 0;
    for (n, (at, c)) in text.char_indices().enumerate() {
        if n == limit {
            return text.split_at(if split == 0 { at } else { split });
        }
        if c.is_whitespace() || matches!(c, '。' | '？' | '！' | '，') {
            split = at + c.len_utf8();
        }
    }
    (text, "")
}

fn passages<'a>(
    text: &'a str,
    fallback: &'a str,
    emotion: Option<Emotion>,
) -> impl Iterator<Item = (&'a str, Cow<'a, str>)> {
    let mut rest = text.trim();
    let language = language(rest, fallback);
    let mut tag = emotion.map(Emotion::tag);
    std::iter::from_fn(move || {
        while !rest.is_empty() {
            let (next, more) = passage(rest, 240 - tag.map_or(0, |tag| tag.len() + 1));
            rest = more.trim_start();
            // Only a typed cue may introduce Soniox markup, never the words being read.
            let mut words = Cow::Borrowed(next);
            if next.contains(['[', ']']) {
                words = Cow::Owned(next.replace(['[', ']'], ""));
                if words.trim().is_empty() {
                    continue;
                }
            }
            if let Some(tag) = tag.take() {
                words = Cow::Owned(format!("{tag} {words}"));
            }
            return Some((language, words));
        }
        None
    })
}

// Alignment may echo the cue, even split across audio packets. Recognition needs only words.
fn remove_cue(spoken: &mut String, cue: &mut &str) {
    if cue.is_empty() {
        return;
    }
    if let Some(rest) = cue.strip_prefix(spoken.as_str()) {
        *cue = rest;
        spoken.clear();
    } else {
        if spoken.starts_with(*cue) {
            spoken.drain(..cue.len());
        }
        *cue = "";
    }
}

pub(crate) async fn speak(
    voice: &mut Synthesis,
    text: &str,
    fallback: &str,
    timed: bool,
    emotion: Option<Emotion>,
    mut play: impl FnMut(&[u8], String) -> Result<()>,
) -> Result<()> {
    let mut cue = emotion.map_or("", Emotion::tag);
    for (language, words) in passages(text, fallback, emotion) {
        voice
            .passage(&words, language, timed, &mut |audio, mut spoken| {
                remove_cue(&mut spoken, &mut cue);
                play(audio, spoken)
            })
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_cue_goes_only_to_the_first_tts_passage_not_the_accent_or_recognizer() {
        for (text, expected) in [("Ναι.", "el"), ("好。", "zh")] {
            let (accent, line) = passages(text, "en", Some(Emotion::Warm)).next().unwrap();
            assert_eq!(accent, expected);
            assert_eq!(line, format!("[warm] {text}"));
        }
        let (_, literal) = passages("Read [shouting] and [warm].", "en", None)
            .next()
            .unwrap();
        assert_eq!(literal, "Read shouting and warm.");
        let long = "开".repeat(500);
        let mut phrases = passages(&long, "en", Some(Emotion::Reassuringly));
        let (_, first) = phrases.next().unwrap();
        assert_eq!(first.chars().count(), 240);
        let mut spoken = first.strip_prefix("[reassuringly] ").unwrap().to_owned();
        for (accent, rest) in phrases {
            assert_eq!(accent, "zh");
            spoken.push_str(&rest);
        }
        assert_eq!(spoken, long);
        for parts in [["[war", "", "m] Ναι."], ["", "Ν", "αι."]] {
            let mut cue = Emotion::Warm.tag();
            let mut echo = String::new();
            for part in parts {
                let mut part = part.to_owned();
                remove_cue(&mut part, &mut cue);
                echo.push_str(&part);
            }
            assert_eq!(echo.trim(), "Ναι.");
        }
    }

    #[test]
    fn mixed_text_keeps_the_primary_delivery_language_not_the_longest_name() {
        for (text, hint, expected) in [
            ("Άνοιξε το GitHub Copilot.", "en", "el"),
            ("打开 GitHub Copilot。", "en", "zh"),
            ("Το Kodosi;", "hr", "el"),
            ("用 Kodosi。", "hr", "zh"),
            ("Άνοιξε GitHub Copilot.", "el", "el"),
            ("Say 你好 in Mandarin.", "en", "en"),
            ("Open the Ελληνικά folder.", "en", "en"),
            ("Open GitHub Copilot.", "zh", "en"),
            ("日本語の設定を開く。", "ja", "ja"),
        ] {
            assert_eq!(language(text, hint), expected, "{text}");
        }
    }

    #[tokio::test]
    async fn agent_context_follows_character_starts_across_audio_only_frames() {
        let (tx, mut rx) = mpsc::channel(4);
        let first = Bytes::from(vec![0; PACKET]);
        let sent = enqueue(first, 0, None, &tx).await.unwrap();
        let timing = Alignment {
            characters: vec!["Ν".into(), "αι".into(), " ".into(), "好".into()],
            character_start_times_seconds: vec![0.08, 0.11, 0.12, 0.21],
        };
        let second = Bytes::from(vec![1; 2 * PACKET]);
        enqueue(second.clone(), sent, Some(timing), &tx)
            .await
            .unwrap();
        drop(tx);
        assert!(rx.recv().await.unwrap().spoken.is_empty());
        let mut pcm = Vec::new();
        let mut words = Vec::new();
        while let Some(packet) = rx.recv().await {
            pcm.extend_from_slice(&packet.audio);
            words.push(packet.spoken);
        }
        assert_eq!(pcm, second);
        assert_eq!(words, ["Ναι ", "好"]);
    }
}
