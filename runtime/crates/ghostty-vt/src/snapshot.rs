//! A terminal as bytes, whole or without its history, and a terminal from such bytes.

use std::{ffi::c_void, mem, ops::RangeInclusive, ptr, slice};

use ghostty_vt_sys::*;

use crate::{Error, Limits, Terminal, pointer, result};

pub(crate) const ENVELOPE: &[u8] = b"GHOSTSNP\x01\x00";
pub(crate) const RECORD_HEADER_BYTES: usize = 10;
const TERMINAL_TAG: u16 = 1;
const READY_TAG: u16 = 5;
const IMAGE_TAGS: RangeInclusive<u16> = 8..=10;
pub(crate) const IMAGE_PIXELS_TAG: u16 = 9;
const TERMINAL_HEADER_BYTES: usize = 103;

fn number<const BYTES: usize>(bytes: &[u8], at: usize) -> [u8; BYTES] {
    let mut number = [0; BYTES];
    number.copy_from_slice(&bytes[at..at + BYTES]);
    number
}

/// The kind of a record and the length of what follows its header.
pub(crate) fn record_header(header: &[u8]) -> (u16, usize) {
    (
        u16::from_le_bytes(number(header, 0)),
        u32::from_le_bytes(number(header, 2)) as usize,
    )
}

// Ghostty's decoder allocates from these fields before it validates the rest of the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotHeader {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u32,
    pub height_px: u32,
    pub scrollback_max_bytes: Option<u64>,
    pub scrollback_max_lines: Option<u64>,
}

impl SnapshotHeader {
    pub fn read(snapshot: &[u8]) -> Result<Self, Error> {
        let (header, fields) = snapshot
            .strip_prefix(ENVELOPE)
            .and_then(|record| record.split_at_checked(RECORD_HEADER_BYTES))
            .ok_or(Error::InvalidValue)?;
        let (tag, bytes) = record_header(header);
        if tag != TERMINAL_TAG || bytes.min(fields.len()) < TERMINAL_HEADER_BYTES {
            return Err(Error::InvalidValue);
        }
        let limit =
            |at| Some(u64::from_le_bytes(number(fields, at))).filter(|limit| *limit != u64::MAX);
        Ok(Self {
            cols: u16::from_le_bytes(number(fields, 0)),
            rows: u16::from_le_bytes(number(fields, 2)),
            width_px: u32::from_le_bytes(number(fields, 4)),
            height_px: u32::from_le_bytes(number(fields, 8)),
            scrollback_max_bytes: limit(87),
            scrollback_max_lines: limit(95),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SnapshotLimits {
    pub text_bytes: usize,
    pub total_bytes: usize,
    pub image_data_bytes: u64,
}

impl Terminal {
    pub fn snapshot(&mut self, limits: SnapshotLimits) -> Result<Vec<u8>, Error> {
        self.encode(true, limits)
    }

    pub fn visible_snapshot(&mut self, limits: SnapshotLimits) -> Result<Vec<u8>, Error> {
        self.encode(false, limits)
    }

    fn encode(&mut self, history: bool, limits: SnapshotLimits) -> Result<Vec<u8>, Error> {
        let mut sink = Sink {
            limits,
            history,
            bytes: Vec::new(),
            header: Vec::new(),
            enveloped: false,
            record: None,
            text_bytes: 0,
            image_bytes: 0,
            visible: None,
            stopped: None,
        };
        let writer = GhosttyWriter {
            write: Some(write),
            userdata: (&raw mut sink).cast(),
        };
        let encoded = unsafe { ghostty_snapshot_encode(self.healthy()?, writer) };
        // The library calls it a failure that the sink stopped it.
        sink.stopped.unwrap_or_else(|| result(encoded))?;
        if !history {
            sink.bytes
                .truncate(sink.visible.ok_or(Error::InvalidValue)?);
        }
        Ok(sink.bytes)
    }

    pub(crate) fn restore(snapshot: &[u8], limits: Limits) -> Result<Self, Error> {
        let header = SnapshotHeader::read(snapshot)?;
        let within = |declared: Option<u64>, limit: usize| {
            declared.is_some_and(|declared| declared <= limit as u64)
        };
        if !within(header.scrollback_max_bytes, limits.scrollback_bytes)
            || !within(header.scrollback_max_lines, limits.scrollback_lines)
        {
            return Err(Error::LimitExceeded);
        }
        let mut decoder = ptr::null_mut();
        result(unsafe {
            ghostty_snapshot_decoder_new_buf(
                ptr::null(),
                &raw mut decoder,
                snapshot.as_ptr(),
                snapshot.len(),
            )
        })?;
        if decoder.is_null() {
            return Err(Error::InvalidValue);
        }
        let decoder = Decoder(decoder);
        for (option, value) in [
            (
                GhosttySnapshotDecoderOption_GHOSTTY_SNAPSHOT_DECODER_OPT_MAX_CONTINUATION_BYTES,
                pointer(&limits.continuation_bytes),
            ),
            (
                GhosttySnapshotDecoderOption_GHOSTTY_SNAPSHOT_DECODER_OPT_RETAIN_CONTINUATION,
                pointer(&true),
            ),
            (
                GhosttySnapshotDecoderOption_GHOSTTY_SNAPSHOT_DECODER_OPT_KITTY_IMAGE_STORAGE_LIMIT,
                pointer(&limits.image_bytes),
            ),
        ] {
            result(unsafe { ghostty_snapshot_decoder_set(decoder.0, option, value) })?;
        }
        let mut raw = ptr::null_mut();
        result(unsafe { ghostty_snapshot_decoder_ready(decoder.0, &raw mut raw) })?;
        let mut terminal = Self::adopt(raw)?;
        let history = decoder.restore_history(snapshot.len());
        // The decoder still writes into the terminal, so it goes first.
        drop(decoder);
        history?;
        terminal.configure(limits)?;
        Ok(terminal)
    }
}

struct Decoder(GhosttySnapshotDecoder);

impl Decoder {
    fn get<T>(&self, data: GhosttySnapshotDecoderData, mut value: T) -> Result<T, Error> {
        result(unsafe { ghostty_snapshot_decoder_get(self.0, data, (&raw mut value).cast()) })?;
        Ok(value)
    }

    fn read(&self) -> Result<usize, Error> {
        self.get(
            GhosttySnapshotDecoderData_GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET,
            0,
        )
    }

    /// A snapshot without history ends before its finish record.
    fn restore_history(&self, bytes: usize) -> Result<(), Error> {
        let mut history = false;
        while history || self.read()? < bytes {
            let next = unsafe { ghostty_snapshot_decoder_next(self.0) };
            if next == GhosttyResult_GHOSTTY_NO_VALUE {
                break;
            }
            result(next)?;
            let kind: GhosttySnapshotDecoderProgressKind = self.get(
                GhosttySnapshotDecoderData_GHOSTTY_SNAPSHOT_DECODER_DATA_PROGRESS_KIND,
                0,
            )?;
            history |= kind
                == GhosttySnapshotDecoderProgressKind_GHOSTTY_SNAPSHOT_DECODER_PROGRESS_KIND_PAGE;
        }
        (self.read()? == bytes).ok_or(Error::InvalidValue)
    }
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { ghostty_snapshot_decoder_free(self.0) };
    }
}

struct Record {
    tag: u16,
    remaining: usize,
    kept: bool,
}

/// Takes a snapshot as the library writes it, record by record, and leaves out what is too large or not wanted.
struct Sink {
    limits: SnapshotLimits,
    history: bool,
    bytes: Vec<u8>,
    header: Vec<u8>,
    enveloped: bool,
    record: Option<Record>,
    text_bytes: usize,
    image_bytes: u64,
    /// Where the bytes end that show the screen. The history follows.
    visible: Option<usize>,
    /// Why the sink takes no more: it has everything, or the snapshot cannot be used.
    stopped: Option<Result<(), Error>>,
}

impl Sink {
    fn accept(&mut self, mut data: &[u8]) -> bool {
        while !data.is_empty() && self.stopped.is_none() {
            let missing = match &self.record {
                Some(record) => record.remaining,
                None => RECORD_HEADER_BYTES - self.header.len(),
            };
            let (part, rest) = data.split_at(missing.min(data.len()));
            data = rest;
            if let Some(record) = &mut self.record {
                if record.kept {
                    self.bytes.extend_from_slice(part);
                }
                record.remaining -= part.len();
            } else {
                self.header.extend_from_slice(part);
                if self.header.len() == RECORD_HEADER_BYTES {
                    self.begin();
                }
            }
            self.finish();
        }
        self.stopped.is_none()
    }

    fn begin(&mut self) {
        let header = mem::take(&mut self.header);
        if !self.enveloped {
            self.enveloped = header == ENVELOPE;
            if self.enveloped {
                self.keep(&header, header.len(), true);
            } else {
                self.stopped = Some(Err(Error::InvalidValue));
            }
            return;
        }
        let (tag, bytes) = record_header(&header);
        let pixels = tag == IMAGE_PIXELS_TAG;
        if self.visible.is_some() && !self.history && !pixels {
            self.stopped = Some(Ok(()));
            return;
        }
        let image_bytes = self.image_bytes.saturating_add(bytes as u64);
        let kept = !pixels || image_bytes <= self.limits.image_data_bytes;
        if kept {
            if pixels {
                self.image_bytes = image_bytes;
            }
            self.keep(
                &header,
                RECORD_HEADER_BYTES + bytes,
                !IMAGE_TAGS.contains(&tag),
            );
        }
        self.record = Some(Record {
            tag,
            remaining: bytes,
            kept,
        });
    }

    fn keep(&mut self, header: &[u8], size: usize, text: bool) {
        if text {
            self.text_bytes += size;
        }
        if self.text_bytes > self.limits.text_bytes
            || size > self.limits.total_bytes - self.bytes.len()
        {
            self.stopped = Some(Err(Error::LimitExceeded));
            return;
        }
        self.bytes.extend_from_slice(header);
    }

    fn finish(&mut self) {
        let Some(record) = self.record.take_if(|record| record.remaining == 0) else {
            return;
        };
        if record.kept && (self.visible.is_some() || record.tag == READY_TAG) {
            self.visible = Some(self.bytes.len());
        }
    }
}

unsafe extern "C" fn write(userdata: *mut c_void, data: *const u8, len: usize) -> bool {
    if userdata.is_null() || data.is_null() || len > isize::MAX as usize {
        return false;
    }
    let sink = unsafe { &mut *userdata.cast::<Sink>() };
    sink.accept(unsafe { slice::from_raw_parts(data, len) })
}
