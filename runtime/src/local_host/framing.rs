//! How messages, output and pictures lie on the socket.

use std::io;

use bytes::{Buf, Bytes};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use uuid::Uuid;

use super::{MAX_FRAME, WRITE_TIMEOUT};
use crate::{
    CommandEnvelope, Error, Result, terminal,
    text::Text,
    video::{Shown, Took},
};

const CHECKPOINT: u8 = 1;
const DATA: u8 = 2;
pub(super) const CONTROL: u8 = 3;
pub(super) const INPUT: u8 = 4;
pub(super) const RESIZE: u8 = 5;
const INPUT_ACK: u8 = 6;
pub(super) const REFRESH: u8 = 7;
/// Begins a frame of a pipe. What an app and its host say beside those is JSON and begins with a brace.
const PIPE: u8 = 8;
const PIPE_HEADER: usize = 17;

const STALE: u8 = 2;
const TAKEN: u8 = 3;
const FAILED: u8 = 4;
const RESTART: u8 = 5;
pub(super) const VIDEO_FRAME_MAX: usize = crate::pipe::MOST_PIPE_FRAME + 1;
pub(super) const PIPE_FRAME_MAX: usize = crate::pipe::MOST_PIPE_FRAME + PIPE_HEADER;

/// What came of one input. When the session shows what went wrong, nobody else has to.
#[derive(Debug, Serialize, Deserialize)]
pub struct InputAck {
    pub accepted: bool,
    pub ended: bool,
    pub shown: bool,
    pub message: Option<Text>,
}

/// What a host says of a terminal beside its bytes.
#[derive(Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(super) enum Control {
    Resize(terminal::Resize),
    Closed { reason: Text, final_sequence: u64 },
}

#[derive(Debug)]
pub enum TerminalFrame {
    InputAck(InputAck),
    Checkpoint {
        bytes: Bytes,
        console: bool,
        next_sequence: u64,
    },
    Data {
        bytes: Bytes,
        sequence: u64,
    },
    Resize(terminal::Resize),
    Closed {
        reason: Text,
        final_sequence: u64,
    },
    Answer(Value),
}
pub(super) const TERMINAL_FRAME_MAX: usize = terminal::TERMINAL_SNAPSHOT_MAX_BYTES + 10;

pub(super) async fn write_checkpoint<W: AsyncWrite + Unpin>(
    writer: &mut W,
    checkpoint: &terminal::Checkpoint,
    next: u64,
) -> Result<()> {
    let mut header = [0; 10];
    header[0] = CHECKPOINT;
    header[1..9].copy_from_slice(&next.to_be_bytes());
    header[9] = u8::from(checkpoint.console);
    write_parts(writer, &header, checkpoint.snapshot()).await
}

pub(super) async fn write_data<W: AsyncWrite + Unpin>(
    writer: &mut W,
    sequence: u64,
    data: &[u8],
) -> Result<()> {
    let mut header = [0; 9];
    header[0] = DATA;
    header[1..].copy_from_slice(&sequence.to_be_bytes());
    write_parts(writer, &header, data).await
}

pub(super) fn input_ack_frame(result: &Result<()>) -> Result<Vec<u8>> {
    let ack = InputAck {
        accepted: result.is_ok(),
        ended: matches!(result, Err(Error::Stopped | Error::NotFound)),
        shown: matches!(result, Err(Error::Input { .. })),
        message: result.as_ref().err().map(Error::text),
    };
    json_frame(INPUT_ACK, &ack)
}

pub(super) fn control_frame(value: &impl Serialize) -> Result<Vec<u8>> {
    json_frame(CONTROL, value)
}

fn json_frame(kind: u8, value: &impl Serialize) -> Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(256);
    bytes.push(kind);
    serde_json::to_writer(&mut bytes, value)?;
    Ok(bytes)
}

pub async fn read_terminal<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<TerminalFrame> {
    let malformed = || Error::Invalid("malformed terminal frame".into());
    let mut bytes = Bytes::from(read_frame(reader).await?);
    match bytes.try_get_u8().map_err(|_| malformed())? {
        CHECKPOINT if bytes.len() > 9 => Ok(TerminalFrame::Checkpoint {
            next_sequence: bytes.get_u64(),
            console: match bytes.get_u8() {
                0 => false,
                1 => true,
                _ => return Err(malformed()),
            },
            bytes,
        }),
        DATA if bytes.len() >= 8 => Ok(TerminalFrame::Data {
            sequence: bytes.get_u64(),
            bytes,
        }),
        INPUT_ACK => Ok(TerminalFrame::InputAck(serde_json::from_slice(&bytes)?)),
        CONTROL => {
            let value: Value = serde_json::from_slice(&bytes)?;
            if value["type"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("term."))
            {
                return Ok(TerminalFrame::Answer(value));
            }
            Ok(match serde_json::from_value(value)? {
                Control::Resize(resize) => TerminalFrame::Resize(resize),
                Control::Closed {
                    reason,
                    final_sequence,
                } => TerminalFrame::Closed {
                    reason,
                    final_sequence,
                },
            })
        }
        _ => Err(malformed()),
    }
}

pub async fn read_shown<R: AsyncRead + Unpin>(reader: &mut FrameReader<R>) -> Result<Shown> {
    let bytes = Bytes::from(read_frame(reader).await?);
    match bytes.first() {
        Some(&stream::viewer::JSON) => Ok(Shown::Message(bytes)),
        Some(&stream::viewer::FRAME) => Ok(Shown::Frame(bytes)),
        Some(&stream::detail::MESSAGE) => Ok(Shown::Detail(bytes)),
        Some(&stream::viewer::SOUND) => Ok(Shown::Sound(bytes)),
        Some(&STALE) if bytes.len() == 2 && bytes[1] <= 1 => Ok(Shown::Stale(bytes[1] == 1)),
        _ => Err(Error::Invalid("malformed video frame".into())),
    }
}
pub(super) async fn write_shown<W: AsyncWrite + Unpin>(
    writer: &mut W,
    shown: &Shown,
) -> Result<()> {
    match shown {
        Shown::Message(bytes)
        | Shown::Frame(bytes)
        | Shown::Detail(bytes)
        | Shown::Sound(bytes) => write_frame(writer, bytes).await,
        Shown::Stale(stale) => write_frame(writer, &[STALE, u8::from(*stale)]).await,
    }
}
pub async fn write_took<W: AsyncWrite + Unpin>(writer: &mut W, took: Took) -> Result<()> {
    let byte = match took {
        Took::Taken => TAKEN,
        Took::Failed => FAILED,
        Took::Restart => RESTART,
    };
    write_frame(writer, &[byte]).await
}
pub(super) async fn read_took<R: AsyncRead + Unpin>(reader: &mut FrameReader<R>) -> Result<Took> {
    match read_frame(reader).await?.as_slice() {
        [TAKEN] => Ok(Took::Taken),
        [FAILED] => Ok(Took::Failed),
        [RESTART] => Ok(Took::Restart),
        _ => Err(Error::Invalid("malformed video answer".into())),
    }
}
pub async fn write_input<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    if bytes.len() > terminal::TERMINAL_INPUT_MAX_BYTES {
        return Err(Error::Invalid("terminal input exceeds 1 MiB".into()));
    }
    write_parts(writer, &[INPUT], bytes).await
}
pub async fn write_control<W: AsyncWrite + Unpin>(
    writer: &mut W,
    command: &CommandEnvelope,
) -> Result<()> {
    write_frame(writer, &control_frame(command)?).await
}
pub async fn write_refresh<W: AsyncWrite + Unpin>(writer: &mut W) -> Result<()> {
    write_frame(writer, &[REFRESH]).await
}
pub async fn write_resize<W: AsyncWrite + Unpin>(
    writer: &mut W,
    cols: u16,
    rows: u16,
) -> Result<()> {
    if cols == 0 || rows == 0 {
        return Err(Error::Invalid("terminal size must be nonzero".into()));
    }
    let mut frame = vec![RESIZE];
    frame.extend(cols.to_be_bytes());
    frame.extend(rows.to_be_bytes());
    write_frame(writer, &frame).await
}
pub(super) async fn read_json<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    reader: &mut FrameReader<R>,
) -> Result<T> {
    serde_json::from_slice(&read_frame(reader).await?).map_err(Into::into)
}
/// What an app and its host say on their one line.
pub(super) enum Said<T> {
    Json(T),
    Frame(Uuid, Bytes),
}
pub(super) async fn read_said<R: AsyncRead + Unpin, T: serde::de::DeserializeOwned>(
    reader: &mut FrameReader<R>,
    most_json: usize,
) -> Result<Said<T>> {
    let mut bytes = Bytes::from(read_frame(reader).await?);
    if bytes.first() == Some(&PIPE) && bytes.len() >= PIPE_HEADER {
        let frame = bytes.split_off(PIPE_HEADER);
        let pipe = Uuid::from_slice(&bytes[1..]).unwrap_or_default();
        return Ok(Said::Frame(pipe, frame));
    }
    if bytes.len() > most_json {
        return Err(Error::Invalid("local frame exceeds its bound".into()));
    }
    Ok(Said::Json(serde_json::from_slice(&bytes)?))
}
pub(super) async fn write_pipe<W: AsyncWrite + Unpin>(
    writer: &mut W,
    pipe: Uuid,
    frame: &[u8],
) -> Result<()> {
    let mut header = [PIPE; PIPE_HEADER];
    header[1..].copy_from_slice(pipe.as_bytes());
    write_parts(writer, &header, frame).await
}
pub(super) async fn write_json<W: AsyncWrite + Unpin + Send, T: Serialize + Sync>(
    writer: &mut W,
    value: &T,
) -> Result<()> {
    write_frame(writer, &serde_json::to_vec(value)?).await
}
pub struct FrameReader<R> {
    pub(super) input: R,
    prefix: [u8; 4],
    prefix_read: usize,
    body: Vec<u8>,
    body_read: usize,
    maximum: usize,
}

impl<R> FrameReader<R> {
    pub fn new(input: R) -> Self {
        Self::up_to(MAX_FRAME, input)
    }

    pub(super) const fn up_to(maximum: usize, input: R) -> Self {
        Self {
            input,
            prefix: [0; 4],
            prefix_read: 0,
            body: Vec::new(),
            body_read: 0,
            maximum,
        }
    }
}

/// Reads a whole frame. What arrived stays with the reader when nobody waits any longer.
pub(super) async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut FrameReader<R>,
) -> Result<Vec<u8>> {
    while reader.prefix_read < 4 {
        let count = reader
            .input
            .read(&mut reader.prefix[reader.prefix_read..])
            .await?;
        if count == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        reader.prefix_read += count;
    }
    if reader.body.is_empty() {
        let size = u32::from_be_bytes(reader.prefix) as usize;
        if size == 0 || size > reader.maximum {
            return Err(Error::Invalid("local frame exceeds its bound".into()));
        }
        reader.body = vec![0; size];
    }
    while reader.body_read < reader.body.len() {
        let count = reader
            .input
            .read(&mut reader.body[reader.body_read..])
            .await?;
        if count == 0 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        reader.body_read += count;
    }
    reader.prefix_read = 0;
    reader.body_read = 0;
    Ok(std::mem::take(&mut reader.body))
}
pub(super) async fn write_frame<W: AsyncWrite + Unpin>(writer: &mut W, bytes: &[u8]) -> Result<()> {
    write_parts(writer, &[], bytes).await
}

async fn write_parts<W: AsyncWrite + Unpin>(
    writer: &mut W,
    header: &[u8],
    payload: &[u8],
) -> Result<()> {
    let length = header.len() + payload.len();
    if length == 0 || length > TERMINAL_FRAME_MAX {
        return Err(Error::Invalid("local frame exceeds its bound".into()));
    }
    let size = u32::try_from(length)
        .map_err(|_| Error::Invalid("local frame length overflow".into()))?
        .to_be_bytes();
    let mut frame = Buf::chain(size.as_slice(), header).chain(payload);
    tokio::time::timeout(WRITE_TIMEOUT, async {
        writer.write_all_buf(&mut frame).await?;
        writer.flush().await
    })
    .await
    .map_err(|_| Error::Other("local client stopped receiving".into()))??;
    Ok(())
}
