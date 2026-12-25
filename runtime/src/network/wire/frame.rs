//! The frames between a session's computer and a viewer, and their bytes.

use std::net::SocketAddr;

use bytes::{Buf as _, Bytes, BytesMut};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use uuid::Uuid;

use super::{
    RAW_BATCH_LIMIT, RAW_CHUNK_LIMIT, Result, TERMINAL_INPUT_MAX_BYTES, TerminalControl,
    decode_control, decode_metadata, encode_control, encode_metadata, flag, invalid, packing, rest,
    within,
};
use crate::{
    network::Error,
    terminal::{CellPixels, Resize, TerminalMetadata},
    text::Text,
};

const INPUT_PREFIX: usize = size_of::<u64>() + size_of::<u32>();
const FRAME_LIMIT: usize = padded(HEADER + INPUT_PREFIX + TERMINAL_INPUT_MAX_BYTES);
pub(crate) const KEYFRAME_PART: usize = 32 * 1024;
pub(crate) const PIPE_PART: usize = 32 * 1024;
pub(crate) const MOST_DIRECT_ADDRESSES: usize = 16;
#[cfg(feature = "host")]
pub(crate) const OUTPUT_FRAME: usize = 32 * 1024;
pub(crate) const FILE_PART: usize = 32 * 1024 - HEADER - 24;
const CALL_REQUEST: usize = 64 * 1024;
pub(crate) const CALL_ANSWER: usize = 512 * 1024;
const CONTROL_LIMIT: usize = 32 * 1024;
const PASTE_LIMIT: usize = 64 * 1024;
const WORD_LIMIT: usize = 4 * 1024;
const HEADER: usize = 7;
const OUTPUT_HEADER: usize = HEADER + 9;
const UNPACKED_OUTPUT_LIMIT: usize = RAW_BATCH_LIMIT * (4 + RAW_CHUNK_LIMIT);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Accept {
    pub protocol_version: u32,
    pub session_id: Uuid,
    pub incarnation_id: Uuid,
    pub host_device_id: String,
    pub canvas_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Refuse {
    pub code: String,
    pub message: Text,
}

const BUSY: &str = "busy";

#[cfg(feature = "host")]
impl Refuse {
    /// Another try can work.
    pub(crate) fn busy(message: Text) -> Self {
        Self {
            code: BUSY.to_owned(),
            message,
        }
    }

    pub(crate) fn unchecked() -> Self {
        Self::busy(text!(
            "The other computer could not check this device. Try again."
        ))
    }

    pub(crate) fn access(message: Text) -> Self {
        Self {
            code: "access".to_owned(),
            message,
        }
    }
}

impl From<Refuse> for Error {
    fn from(refuse: Refuse) -> Self {
        if refuse.code == BUSY {
            return Self::Busy;
        }
        Self::Backend {
            status: 403,
            message: refuse.message,
            limit: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct End {
    pub final_sequence: u64,
    pub reason: Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ControlResult {
    pub request_id: Uuid,
    pub accepted: bool,
    pub message: Option<Text>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FileOffer {
    pub id: Uuid,
    pub size: u64,
    pub sha256: String,
    pub name: String,
    #[serde(rename = "use")]
    pub to: FileUse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileUse {
    Paste,
    Canvas,
    Page,
    Dosi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum FileStep {
    Receiving,
    Done,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FileArrival {
    pub id: Uuid,
    pub received: u64,
    pub at: u64,
    pub step: FileStep,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<Text>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum Frame {
    /// Which line of typing a viewer carries on.
    Typing {
        line: Uuid,
    },
    /// How far the session has that line.
    Typed {
        offset: u64,
    },
    Accept(Accept),
    Refuse(Refuse),
    Keyframe {
        next_sequence: u64,
        more: bool,
        part: Bytes,
    },
    Output {
        first_sequence: u64,
        chunks: Vec<Bytes>,
    },
    Resize(Resize),
    Metadata(TerminalMetadata),
    Heartbeat {
        number: u32,
        next_sequence: u64,
    },
    End(End),
    Ack {
        received: u64,
    },
    Input {
        offset: u64,
        heartbeat: u32,
        bytes: Bytes,
    },
    Control {
        request_id: Uuid,
        control: TerminalControl,
    },
    Refresh,
    InputAck {
        offset: u64,
    },
    ControlResult(ControlResult),
    Request(Value),
    Answer(Value),
    ControlValue {
        request_id: Uuid,
        value: Value,
    },
    CanvasPart {
        request_id: Uuid,
        more: bool,
        part: Bytes,
    },
    File(FileOffer),
    FilePart {
        id: Uuid,
        offset: u64,
        bytes: Bytes,
    },
    FileArrival(FileArrival),
    PipeOpen {
        pipe: Uuid,
        key: String,
        name: String,
    },
    PipeData {
        pipe: Uuid,
        more: bool,
        part: Bytes,
    },
    PipeClose {
        pipe: Uuid,
    },
    PathOffer {
        addresses: Vec<SocketAddr>,
    },
    PathAnswer {
        addresses: Vec<SocketAddr>,
    },
    MediaOffer {
        pipe: Uuid,
        flow: u16,
    },
}

impl Frame {
    pub(crate) const fn carries_output(&self) -> bool {
        matches!(
            self,
            Self::Keyframe { .. }
                | Self::Output { .. }
                | Self::PipeData { .. }
                | Self::CanvasPart { .. }
        )
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>> {
        match self {
            Self::Typing { line } => framed(1, &[line.as_bytes()]),
            Self::Accept(accept) => framed(2, &[&serde_json::to_vec(accept)?]),
            Self::Refuse(refuse) => framed(3, &[&serde_json::to_vec(refuse)?]),
            Self::Keyframe {
                next_sequence,
                more,
                part,
            } => {
                let part = within(part, KEYFRAME_PART)?;
                framed(4, &[&next_sequence.to_be_bytes(), &[u8::from(*more)], part])
            }
            Self::Output {
                first_sequence,
                chunks,
            } => encode_output(*first_sequence, chunks),
            Self::Resize(resize) => framed(
                6,
                &[
                    &resize.rows.to_be_bytes(),
                    &resize.cols.to_be_bytes(),
                    &resize.cell.width.to_be_bytes(),
                    &resize.cell.height.to_be_bytes(),
                    &resize.at_sequence.to_be_bytes(),
                ],
            ),
            Self::Metadata(metadata) => framed(7, &[&encode_metadata(metadata)?]),
            Self::Heartbeat {
                number,
                next_sequence,
            } => framed(8, &[&number.to_be_bytes(), &next_sequence.to_be_bytes()]),
            Self::End(end) => framed(9, &[&serde_json::to_vec(end)?]),
            Self::Ack { received } => framed(10, &[&received.to_be_bytes()]),
            Self::Input {
                offset,
                heartbeat,
                bytes,
            } => {
                let bytes = filled(bytes, TERMINAL_INPUT_MAX_BYTES)?;
                framed(
                    11,
                    &[&offset.to_be_bytes(), &heartbeat.to_be_bytes(), bytes],
                )
            }
            Self::Control {
                request_id,
                control,
            } => {
                let body = encode_control(control)?;
                let body = within(&body, control_limit(control))?;
                framed(12, &[request_id.as_bytes(), body])
            }
            Self::Refresh => framed(13, &[]),
            Self::InputAck { offset } => framed(14, &[&offset.to_be_bytes()]),
            Self::ControlResult(result) => framed(15, &[&serde_json::to_vec(result)?]),
            Self::Request(request) => framed(16, &[&call_json(request, CALL_REQUEST)?]),
            Self::Answer(answer) => framed(17, &[&call_json(answer, CALL_ANSWER)?]),
            Self::ControlValue { request_id, value } => {
                let value = call_json(value, CALL_ANSWER)?;
                framed(18, &[request_id.as_bytes(), &value])
            }
            Self::File(offer) => framed(19, &[&serde_json::to_vec(offer)?]),
            Self::FilePart { id, offset, bytes } => {
                let bytes = filled(bytes, FILE_PART)?;
                framed(20, &[id.as_bytes(), &offset.to_be_bytes(), bytes])
            }
            Self::FileArrival(arrival) => framed(21, &[&serde_json::to_vec(arrival)?]),
            Self::PipeOpen { pipe, key, name } => {
                let names = serde_json::to_vec(&(key, name))?;
                framed(22, &[pipe.as_bytes(), within(&names, CONTROL_LIMIT)?])
            }
            Self::PipeData { pipe, more, part } => {
                let part = within(part, PIPE_PART)?;
                framed(23, &[pipe.as_bytes(), &[u8::from(*more)], part])
            }
            Self::PipeClose { pipe } => framed(24, &[pipe.as_bytes()]),
            Self::PathOffer { addresses } => framed(25, &[&serde_json::to_vec(few(addresses)?)?]),
            Self::PathAnswer { addresses } => framed(26, &[&serde_json::to_vec(few(addresses)?)?]),
            Self::MediaOffer { pipe, flow } => framed(27, &[pipe.as_bytes(), &flow.to_be_bytes()]),
            Self::CanvasPart {
                request_id,
                more,
                part,
            } => {
                let part = filled(part, PIPE_PART)?;
                framed(28, &[request_id.as_bytes(), &[u8::from(*more)], part])
            }
            Self::Typed { offset } => framed(29, &[&offset.to_be_bytes()]),
        }
    }

    pub(crate) fn take(buffer: &mut BytesMut) -> Result<Option<(Self, usize)>> {
        if buffer.len() < 3 {
            return Ok(None);
        }
        let length = 3 + size(&mut &buffer[..])?;
        if !(HEADER..=FRAME_LIMIT).contains(&length) {
            return Err(invalid("Terminal frame has an invalid length."));
        }
        let Some(mut frame) = buffer.get(3..length) else {
            return Ok(None);
        };
        let kind = frame.try_get_u8()?;
        let size = size(&mut frame)?;
        let (body, _padding) = frame
            .split_at_checked(size)
            .filter(|(_, padding)| padding.iter().all(|byte| *byte == 0))
            .ok_or_else(|| invalid("Terminal frame has an invalid body."))?;
        let frame = Self::decode(kind, body)?;
        buffer.advance(length);
        Ok(Some((frame, length)))
    }

    fn decode(kind: u8, mut bytes: &[u8]) -> Result<Self> {
        let body = &mut bytes;
        let frame = match kind {
            1 => Self::Typing { line: id(body)? },
            2 => Self::Accept(json(body, WORD_LIMIT)?),
            3 => Self::Refuse(json(body, WORD_LIMIT)?),
            4 => Self::Keyframe {
                next_sequence: body.try_get_u64()?,
                more: flag(body)?,
                part: Bytes::copy_from_slice(within(rest(body), KEYFRAME_PART)?),
            },
            5 => decode_output(body)?,
            6 => Self::Resize(Resize {
                rows: body.try_get_u16()?,
                cols: body.try_get_u16()?,
                cell: CellPixels {
                    width: body.try_get_u32()?,
                    height: body.try_get_u32()?,
                },
                at_sequence: body.try_get_u64()?,
            }),
            7 => Self::Metadata(decode_metadata(rest(body))?),
            8 => Self::Heartbeat {
                number: body.try_get_u32()?,
                next_sequence: body.try_get_u64()?,
            },
            9 => Self::End(json(body, WORD_LIMIT)?),
            10 => Self::Ack {
                received: body.try_get_u64()?,
            },
            11 => Self::Input {
                offset: body.try_get_u64()?,
                heartbeat: body.try_get_u32()?,
                bytes: Bytes::copy_from_slice(filled(rest(body), TERMINAL_INPUT_MAX_BYTES)?),
            },
            12 => {
                let request_id = id(body)?;
                let body = within(rest(body), PASTE_LIMIT)?;
                let control = decode_control(body)?;
                within(body, control_limit(&control))?;
                Self::Control {
                    request_id,
                    control,
                }
            }
            13 => Self::Refresh,
            14 => Self::InputAck {
                offset: body.try_get_u64()?,
            },
            15 => Self::ControlResult(json(body, WORD_LIMIT)?),
            16 => Self::Request(call_value(within(rest(body), CALL_REQUEST)?)?),
            17 => Self::Answer(call_value(within(rest(body), CALL_ANSWER)?)?),
            18 => Self::ControlValue {
                request_id: id(body)?,
                value: call_value(within(rest(body), CALL_ANSWER)?)?,
            },
            19 => Self::File(json(body, WORD_LIMIT)?),
            20 => Self::FilePart {
                id: id(body)?,
                offset: body.try_get_u64()?,
                bytes: Bytes::copy_from_slice(filled(rest(body), FILE_PART)?),
            },
            21 => Self::FileArrival(json(body, WORD_LIMIT)?),
            22 => {
                let pipe = id(body)?;
                let (key, name) = json(body, CONTROL_LIMIT)?;
                Self::PipeOpen { pipe, key, name }
            }
            23 => Self::PipeData {
                pipe: id(body)?,
                more: flag(body)?,
                part: Bytes::copy_from_slice(within(rest(body), PIPE_PART)?),
            },
            24 => Self::PipeClose { pipe: id(body)? },
            25 => Self::PathOffer {
                addresses: few(json(body, CONTROL_LIMIT)?)?,
            },
            26 => Self::PathAnswer {
                addresses: few(json(body, CONTROL_LIMIT)?)?,
            },
            27 => Self::MediaOffer {
                pipe: id(body)?,
                flow: body.try_get_u16()?,
            },
            28 => Self::CanvasPart {
                request_id: id(body)?,
                more: flag(body)?,
                part: Bytes::copy_from_slice(filled(rest(body), PIPE_PART)?),
            },
            29 => Self::Typed {
                offset: body.try_get_u64()?,
            },
            _ => return Err(invalid("Unsupported terminal frame.")),
        };
        if !body.is_empty() {
            return Err(invalid("Terminal frame has an invalid body."));
        }
        Ok(frame)
    }
}

fn id(body: &mut &[u8]) -> Result<Uuid> {
    Ok(Uuid::from_u128(body.try_get_u128()?))
}

fn json<T: DeserializeOwned>(body: &mut &[u8], most: usize) -> Result<T> {
    Ok(serde_json::from_slice(within(rest(body), most)?)?)
}

/// Like `within`, for a part that carries something.
fn filled(part: &[u8], most: usize) -> Result<&[u8]> {
    if part.is_empty() {
        return Err(invalid("Terminal frame carries nothing."));
    }
    within(part, most)
}

/// What a person pastes can be longer than any other control.
const fn control_limit(control: &TerminalControl) -> usize {
    if matches!(control, TerminalControl::Paste { .. }) {
        PASTE_LIMIT
    } else {
        CONTROL_LIMIT
    }
}

fn few<T: AsRef<[SocketAddr]>>(addresses: T) -> Result<T> {
    if addresses.as_ref().len() > MOST_DIRECT_ADDRESSES {
        return Err(invalid("A direct path has too many addresses."));
    }
    Ok(addresses)
}

#[cfg(feature = "host")]
pub(crate) fn answer_fits(value: &Value) -> bool {
    call_json(value, CALL_ANSWER).is_ok()
}

#[cfg(feature = "host")]
pub(crate) fn pack_canvas_read(value: &Value) -> Result<Bytes> {
    let json = call_json(value, CALL_ANSWER)?;
    let mut packed = vec![0; CALL_ANSWER];
    let size = packing::pack_output(&json, &mut packed)?
        .ok_or_else(|| invalid("A canvas answer exceeds its bound."))?;
    packed.truncate(size);
    Ok(packed.into_boxed_slice().into())
}

pub(crate) fn unpack_canvas_read(packed: &[u8]) -> Result<Value> {
    call_value(&packing::unpack(packed, CALL_ANSWER)?)
}

fn call_json(value: &Value, limit: usize) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(value)?;
    if !value.is_object() || body.len() > limit {
        return Err(invalid(
            "The message to the other computer exceeds its bound.",
        ));
    }
    Ok(body)
}

fn call_value(body: &[u8]) -> Result<Value> {
    let value: Value = serde_json::from_slice(body)?;
    if value.is_object() {
        Ok(value)
    } else {
        Err(invalid("The other computer sent an invalid message."))
    }
}

fn framed(kind: u8, parts: &[&[u8]]) -> Result<Vec<u8>> {
    let size = HEADER + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut frame = Vec::with_capacity(padded(size));
    frame.resize(HEADER, 0);
    for part in parts {
        frame.extend_from_slice(part);
    }
    finish_frame(kind, frame)
}

fn finish_frame(kind: u8, mut frame: Vec<u8>) -> Result<Vec<u8>> {
    let length = padded(frame.len());
    if length > FRAME_LIMIT {
        return Err(invalid("Terminal frame exceeds its bound."));
    }
    let body = size_bytes(frame.len() - HEADER)?;
    frame[..3].copy_from_slice(&size_bytes(length - 3)?);
    frame[3] = kind;
    frame[4..HEADER].copy_from_slice(&body);
    frame.resize(length, 0);
    Ok(frame)
}

fn encode_output(first_sequence: u64, chunks: &[Bytes]) -> Result<Vec<u8>> {
    if chunks.is_empty()
        || chunks.len() > RAW_BATCH_LIMIT
        || chunks.iter().any(|chunk| chunk.len() > RAW_CHUNK_LIMIT)
    {
        return Err(invalid("Terminal output batch exceeds its bound."));
    }
    let size = chunks.iter().map(|chunk| 4 + chunk.len()).sum::<usize>();
    let mut plain = Vec::with_capacity(padded(OUTPUT_HEADER + size));
    plain.resize(OUTPUT_HEADER, 0);
    for chunk in chunks {
        plain.extend_from_slice(
            &u32::try_from(chunk.len())
                .map_err(|_| invalid("Terminal output chunk is too large."))?
                .to_be_bytes(),
        );
        plain.extend_from_slice(chunk);
    }
    #[cfg(feature = "host")]
    if size >= packing::PACK_FROM {
        let limit = (plain.len() - 1) & !padding_mask(plain.len() - 1);
        let mut packed = vec![0; limit.min(FRAME_LIMIT)];
        if let Some(used) =
            packing::pack_output(&plain[OUTPUT_HEADER..], &mut packed[OUTPUT_HEADER..])?
        {
            packed.truncate(OUTPUT_HEADER + used);
            packed[OUTPUT_HEADER - 1] = 1;
            plain = packed;
        }
    }
    plain[HEADER..HEADER + 8].copy_from_slice(&first_sequence.to_be_bytes());
    finish_frame(5, plain)
}

fn decode_output(body: &mut &[u8]) -> Result<Frame> {
    let first_sequence = body.try_get_u64()?;
    let packed = flag(body)?;
    let mut plain = Bytes::from(if packed {
        packing::unpack(rest(body), UNPACKED_OUTPUT_LIMIT)?
    } else {
        rest(body).to_vec()
    });
    let mut chunks = Vec::new();
    while !plain.is_empty() {
        let size = plain.try_get_u32()? as usize;
        if size > RAW_CHUNK_LIMIT.min(plain.len()) || chunks.len() == RAW_BATCH_LIMIT {
            return Err(invalid("Terminal output frame is invalid."));
        }
        chunks.push(plain.split_to(size));
    }
    if chunks.is_empty() {
        return Err(invalid("Terminal output frame is empty."));
    }
    Ok(Frame::Output {
        first_sequence,
        chunks,
    })
}

pub(crate) const fn padded(length: usize) -> usize {
    let mask = padding_mask(length);
    (length + mask) & !mask
}

const fn padding_mask(length: usize) -> usize {
    if length <= 1024 {
        return 63;
    }
    let exponent = length.ilog2();
    let bits = exponent.bit_width();
    (1usize << (exponent - bits)) - 1
}

/// A size takes three bytes.
fn size_bytes(size: usize) -> Result<[u8; 3]> {
    let bytes = u32::try_from(size)
        .ok()
        .filter(|size| *size < 1 << 24)
        .ok_or_else(|| invalid("Terminal frame exceeds its bound."))?
        .to_be_bytes();
    Ok([bytes[1], bytes[2], bytes[3]])
}

fn size(bytes: &mut &[u8]) -> Result<usize> {
    let mut size = [0; 4];
    bytes.try_copy_to_slice(&mut size[1..])?;
    Ok(u32::from_be_bytes(size) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::strategy::Strategy as _;

    fn round_trip(frame: &Frame) -> Frame {
        let mut encoded = BytesMut::from(frame.encode().unwrap().as_slice());
        let length = encoded.len();
        encoded.extend_from_slice(b"next");
        let (decoded, used) = Frame::take(&mut encoded).unwrap().unwrap();
        assert_eq!((used, encoded.as_ref()), (length, &b"next"[..]));
        decoded
    }

    proptest::proptest! {
        #[test]
        fn terminal_writes_survive_batching_compression_and_fragmentation(
            first_sequence in proptest::num::u64::ANY,
            writes in proptest::collection::vec(proptest::prop_oneof![
                proptest::collection::vec(proptest::num::u8::ANY, 1..128),
                (1..2048usize).prop_map(|size| vec![b'x'; size]),
            ], 1..12),
            cut in 0..4096usize,
        ) {
            let chunks: Vec<_> = writes.into_iter().map(Bytes::from).collect();
            let frame = Frame::Output { first_sequence, chunks: chunks.clone() };
            let encoded = frame.encode().unwrap();
            if encoded[OUTPUT_HEADER - 1] == 1 {
                let raw_size = chunks.iter().map(|chunk| 4 + chunk.len()).sum::<usize>();
                assert!(encoded.len() < padded(OUTPUT_HEADER + raw_size));
            }
            let cut = cut % encoded.len();
            let mut received = BytesMut::from(&encoded[..cut]);
            assert!(Frame::take(&mut received).unwrap().is_none());
            assert_eq!(received, &encoded[..cut]);
            received.extend_from_slice(&encoded[cut..]);
            let next = Frame::Ack { received: first_sequence }.encode().unwrap();
            received.extend_from_slice(&next);
            let (decoded, used) = Frame::take(&mut received).unwrap().unwrap();
            assert_eq!(used, encoded.len());
            assert_eq!(received, next);
            let Frame::Output { first_sequence: start, chunks: actual } = decoded else {
                panic!("lost terminal output");
            };
            assert_eq!(start, first_sequence);
            assert_eq!(actual, chunks);
        }
    }

    #[test]
    fn a_maximum_paste_fits_with_its_header_and_padding() {
        let limit = crate::terminal::TERMINAL_INPUT_MAX_BYTES;
        let paste = |n| Frame::Input {
            offset: 0,
            heartbeat: 4,
            bytes: Bytes::from(vec![b'x'; n]),
        };
        assert!(
            matches!(round_trip(&paste(limit)), Frame::Input { bytes, .. } if bytes.len() == limit)
        );
        assert!(paste(limit + 1).encode().is_err());
    }

    #[test]
    fn a_compact_input_uses_the_same_wire_layout_and_leaves_the_next_record_in_place() {
        let input = Frame::Input {
            offset: 2,
            heartbeat: 7,
            bytes: Bytes::from_static(b"\x03"),
        };
        let mut expected = vec![
            0, 0, 61, 11, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 7, 3,
        ];
        expected.resize(64, 0);
        assert_eq!(input.encode().unwrap(), expected);

        let mut buffer = BytesMut::from(expected.as_slice());
        let ack = Frame::Ack { received: 9 }.encode().unwrap();
        buffer.extend_from_slice(&ack);
        let next = buffer[expected.len()..].as_ptr();
        let (decoded, size) = Frame::take(&mut buffer).unwrap().unwrap();
        assert_eq!(size, expected.len());
        assert!(
            matches!(decoded, Frame::Input { offset: 2, heartbeat: 7, bytes } if bytes.as_ref() == b"\x03")
        );
        assert_eq!(buffer.as_ptr(), next);
        assert_eq!(buffer, ack);
    }

    #[test]
    fn a_frame_is_complete_only_with_all_its_bytes_and_zero_padding() {
        let encoded = Frame::Ack { received: 5 }.encode().unwrap();
        for cut in 0..encoded.len() {
            let mut partial = BytesMut::from(&encoded[..cut]);
            assert!(Frame::take(&mut partial).unwrap().is_none());
            assert_eq!(partial, &encoded[..cut]);
        }
        for index in HEADER + 8..encoded.len() {
            let mut damaged = BytesMut::from(encoded.as_slice());
            damaged[index] = 1;
            assert!(Frame::take(&mut damaged).is_err());
        }
        assert!(Frame::take(&mut BytesMut::from(&[0, 0, 1, 10][..])).is_err());
        assert!(
            Frame::Control {
                request_id: Uuid::now_v7(),
                control: TerminalControl::Input { bytes: vec![1] },
            }
            .encode()
            .is_err()
        );
    }

    #[test]
    fn padding_hides_small_differences_and_adds_at_most_an_eighth() {
        assert_eq!(
            (padded(1), padded(64), padded(65), padded(1024)),
            (64, 64, 128, 1024)
        );
        for length in 1025..=FRAME_LIMIT {
            let bucket = padded(length);
            assert!(
                bucket >= length && bucket - length <= length / 8,
                "{length}"
            );
            assert_eq!(padded(bucket), bucket);
            assert!(padded(length - 1) <= bucket);
        }
        assert_eq!(padded(1025), padded(1030));
    }
}
