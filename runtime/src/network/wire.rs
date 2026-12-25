//! How requests, answers and frames look on their way, and what of them is refused.

use serde::Deserialize;
use serde_json::Value;
use uuid::Uuid;

use super::{Result, TerminalControl, TerminalStatus, invalid};
use crate::protocol::check::Checked as _;
use crate::terminal::{
    TERMINAL_CHECKPOINT_SCHEMA_VERSION, TERMINAL_INPUT_MAX_BYTES, TERMINAL_SNAPSHOT_MAX_BYTES,
};

mod frame;
mod packing;
#[cfg(any(feature = "host", test))]
pub(crate) use frame::KEYFRAME_PART;
pub(crate) use frame::MOST_DIRECT_ADDRESSES;
#[cfg(feature = "host")]
pub(crate) use frame::{Accept, OUTPUT_FRAME, Refuse, answer_fits, pack_canvas_read};
pub(crate) use frame::{
    CALL_ANSWER, ControlResult, End, FILE_PART, FileArrival, FileOffer, FileStep, FileUse, Frame,
    PIPE_PART, unpack_canvas_read,
};

pub(crate) const RAW_CHUNK_LIMIT: usize = 64 * 1024;
pub(crate) const RAW_BATCH_LIMIT: usize = 128;
const METADATA_LIMIT: usize = 96 * 1024;
const CHECKPOINT_HEADER: usize = 9;
const SNAPSHOT_LIMIT: usize = TERMINAL_SNAPSHOT_MAX_BYTES + CHECKPOINT_HEADER + METADATA_LIMIT;
pub(crate) const PACKED_SNAPSHOT_LIMIT: usize = 2 * SNAPSHOT_LIMIT;

#[expect(
    clippy::struct_excessive_bools,
    reason = "the server's facts of a session"
)]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SessionDto {
    pub id: Uuid,
    pub incarnation_id: Uuid,
    pub name: String,
    pub owner_user_id: String,
    pub owner_name: String,
    pub host_device_id: String,
    pub host_name: String,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub shared_with: Vec<String>,
    pub authorization_revision: u64,
    pub host_online: bool,
    pub status: Option<TerminalStatus>,
    pub project_sequence: u64,
    #[cfg(feature = "host")]
    pub project_choice: Option<ProjectChoice>,
    pub hidden: bool,
    #[cfg(feature = "host")]
    pub close_request: Option<CloseRequest>,
    pub restored_from: Option<Uuid>,
    pub marked_unread: bool,
    pub dosi: bool,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectChoice {
    pub device_id: String,
    pub signature: String,
    pub history: String,
}

#[cfg(feature = "host")]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CloseRequest {
    pub user_id: String,
    pub device_id: String,
    pub signature: String,
}

impl From<SessionDto> for super::RemoteSession {
    fn from(dto: SessionDto) -> Self {
        Self {
            id: dto.id,
            incarnation_id: dto.incarnation_id,
            name: dto.name,
            owner_user_id: dto.owner_user_id,
            owner_name: dto.owner_name,
            host_device_id: dto.host_device_id,
            host_name: dto.host_name,
            project_id: dto.project_id,
            project_name: dto.project_name,
            shared_with: dto.shared_with,
            online: dto.host_online,
            status: dto.status.filter(TerminalStatus::is_valid),
            hidden: dto.hidden,
            restored_from: dto.restored_from.filter(|replaced| *replaced != dto.id),
            marked_unread: dto.marked_unread,
            dosi: dto.dosi,
        }
    }
}

pub(crate) fn encode_control(control: &TerminalControl) -> Result<Vec<u8>> {
    check_control(control)?;
    Ok(serde_json::to_vec(control)?)
}

pub(crate) fn decode_control(value: &[u8]) -> Result<TerminalControl> {
    let control = serde_json::from_slice(value)?;
    check_control(&control)?;
    Ok(control)
}

fn check_control(control: &TerminalControl) -> Result<()> {
    let refused = match control {
        TerminalControl::Paste { names, text } => {
            names.len() > crate::terminal::MOST_PASTED_FILES
                || names
                    .iter()
                    .any(|name| !crate::terminal::is_file_name(name))
                || text.len() > crate::terminal::MOST_PASTED_TEXT
                || names.is_empty() && text.is_empty()
        }
        TerminalControl::Canvas { request } => !request.is_valid(),
        TerminalControl::Agent { change } => change.is_empty() || !change.is_valid(),
        _ => false,
    };
    (!refused).ok_or_else(|| invalid("The terminal control is not valid."))
}

pub(crate) fn text<'a>(value: &'a Value, field: &str) -> Result<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(format!("Missing {field}.")))
}
pub(crate) fn id(value: &Value, field: &str) -> Result<Uuid> {
    Uuid::parse_str(text(value, field)?).map_err(|_| invalid(format!("Invalid {field}.")))
}
pub(crate) fn hosts(value: &Value) -> Result<Vec<String>> {
    value
        .get("deviceIds")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("Invalid deviceIds."))?
        .iter()
        .map(|device| {
            device
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| invalid("Invalid deviceIds."))
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    pub surface: String,
    pub project: Option<Uuid>,
    pub sequence: Option<u64>,
}

impl Change {
    pub(crate) fn of(surface: &str) -> Self {
        Self {
            surface: surface.to_owned(),
            project: None,
            sequence: None,
        }
    }

    pub(crate) fn read(value: &Value) -> Result<Self> {
        let project = match value.get("projectId") {
            None | Some(Value::Null) => None,
            Some(_) => Some(id(value, "projectId")?),
        };
        Ok(Self {
            surface: text(value, "surface")?.to_owned(),
            project,
            sequence: value.get("sequence").and_then(Value::as_u64),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TerminalNotice {
    pub session: Uuid,
    pub incarnation: Uuid,
    pub online: bool,
    pub status: Option<TerminalStatus>,
}

impl TerminalNotice {
    pub(crate) fn read(value: &Value) -> Result<Self> {
        Ok(Self {
            session: id(value, "sessionId")?,
            incarnation: id(value, "incarnationId")?,
            online: value
                .get("online")
                .and_then(Value::as_bool)
                .ok_or_else(|| invalid("Invalid online."))?,
            status: match value.get("status") {
                None | Some(Value::Null) => None,
                Some(status) => Some(serde_json::from_value::<TerminalStatus>(status.clone())?)
                    .filter(TerminalStatus::is_valid),
            },
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct Elsewhere {
    pub kodosi: bool,
    pub here: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Notice {
    Changed(Change),
    Terminal(TerminalNotice),
    Hosts(Vec<String>),
    Elsewhere(Elsewhere),
}
pub(crate) fn decode_b64(value: &Value, field: &str, limit: usize) -> Result<Vec<u8>> {
    crate::identity::crypto::decode(text(value, field)?, limit)
}

#[cfg(any(feature = "host", test))]
pub(crate) fn snapshot_parts(
    checkpoint: &crate::terminal::Checkpoint,
) -> Result<Vec<bytes::Bytes>> {
    let packed = bytes::Bytes::from(packing::pack(&encode_checkpoint(checkpoint)?)?);
    Ok((0..packed.len())
        .step_by(KEYFRAME_PART)
        .map(|at| packed.slice(at..packed.len().min(at + KEYFRAME_PART)))
        .collect())
}

pub(crate) fn snapshot(packed: &[u8]) -> Result<crate::terminal::Checkpoint> {
    let encoded = packing::unpack(packed, SNAPSHOT_LIMIT)?;
    decode_checkpoint(bytes::Bytes::from(encoded.into_boxed_slice()))
}

fn encode_metadata(metadata: &crate::terminal::TerminalMetadata) -> Result<Vec<u8>> {
    if !metadata.is_valid() {
        return Err(invalid("Invalid terminal metadata."));
    }
    let encoded = serde_json::to_vec(metadata)?;
    if encoded.len() > METADATA_LIMIT {
        return Err(invalid("Terminal metadata exceeds its bound."));
    }
    Ok(encoded)
}

fn decode_metadata(encoded: &[u8]) -> Result<crate::terminal::TerminalMetadata> {
    if encoded.len() > METADATA_LIMIT {
        return Err(invalid("Terminal metadata exceeds its bound."));
    }
    let metadata: crate::terminal::TerminalMetadata = serde_json::from_slice(encoded)?;
    if !metadata.is_valid() {
        return Err(invalid("Invalid terminal metadata."));
    }
    Ok(metadata)
}

#[cfg(any(feature = "host", test))]
fn encode_checkpoint(checkpoint: &crate::terminal::Checkpoint) -> Result<Vec<u8>> {
    let bytes = checkpoint.snapshot();
    let metadata = checkpoint
        .metadata
        .as_deref()
        .map(encode_metadata)
        .transpose()?
        .unwrap_or_default();
    let mut encoded = Vec::with_capacity(CHECKPOINT_HEADER + bytes.len() + metadata.len());
    encoded.extend_from_slice(&TERMINAL_CHECKPOINT_SCHEMA_VERSION.to_be_bytes());
    encoded.push(u8::from(checkpoint.console));
    encoded.extend_from_slice(
        &u32::try_from(bytes.len())
            .map_err(|_| invalid("Checkpoint is too large."))?
            .to_be_bytes(),
    );
    encoded.extend_from_slice(bytes);
    encoded.extend_from_slice(&metadata);
    Ok(encoded)
}

fn decode_checkpoint(encoded: bytes::Bytes) -> Result<crate::terminal::Checkpoint> {
    use crate::terminal::Checkpoint;
    if encoded.len() < CHECKPOINT_HEADER || encoded.len() > SNAPSHOT_LIMIT {
        return Err(invalid("Checkpoint plaintext has invalid length."));
    }
    let schema = u32::from_be_bytes(
        encoded[..4]
            .try_into()
            .map_err(|_| invalid("Invalid schema."))?,
    );
    if schema != TERMINAL_CHECKPOINT_SCHEMA_VERSION {
        return Err(invalid("Unsupported terminal checkpoint schema."));
    }
    let console = match encoded[4] {
        0 => false,
        1 => true,
        _ => return Err(invalid("Invalid console state.")),
    };
    let len = u32::from_be_bytes(
        encoded[5..CHECKPOINT_HEADER]
            .try_into()
            .map_err(|_| invalid("Invalid checkpoint length."))?,
    ) as usize;
    if len == 0
        || len > TERMINAL_SNAPSHOT_MAX_BYTES
        || encoded.len() < CHECKPOINT_HEADER + len
        || encoded.len() - CHECKPOINT_HEADER - len > METADATA_LIMIT
    {
        return Err(invalid("Checkpoint length disagrees with envelope."));
    }
    let snapshot = encoded.slice(CHECKPOINT_HEADER..CHECKPOINT_HEADER + len);
    let mut checkpoint =
        Checkpoint::new(snapshot, console).map_err(|error| invalid(error.to_string()))?;
    if encoded.len() > CHECKPOINT_HEADER + len {
        checkpoint.metadata = Some(Box::new(decode_metadata(
            &encoded[CHECKPOINT_HEADER + len..],
        )?));
    }
    Ok(checkpoint)
}
