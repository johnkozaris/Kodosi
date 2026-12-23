//! One page of a saved conversation, from the end of its file towards the start.

use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
};

use super::{ConversationPage, Provider, decode, storage};

const TOO_LONG: &str = "A transcript record exceeds this page's byte limit; load an earlier page";

pub(super) fn page(
    mut file: File,
    provider: Provider,
    before_byte: Option<u64>,
    limit: Option<usize>,
    max_bytes: Option<usize>,
) -> Result<ConversationPage, String> {
    let limit = storage::bounded("limit", limit.unwrap_or(100), 500)?;
    let max_bytes = storage::bounded("maxBytes", max_bytes.unwrap_or(256 * 1024), 1024 * 1024)?;
    let source_file_bytes = file
        .metadata()
        .map_err(|error| format!("Could not inspect transcript: {error}"))?
        .len();
    let before_byte = before_byte.unwrap_or(source_file_bytes);
    if before_byte > source_file_bytes {
        return Err("Transcript changed while paging; refresh from the newest page".to_owned());
    }
    let page = |entries, start: u64, degraded: Option<&str>| ConversationPage {
        entries,
        next_before_byte: (start > 0).then_some(start),
        source_file_bytes,
        degraded_reason: degraded.map(str::to_owned),
    };
    if before_byte == 0 {
        return Ok(page(Vec::new(), 0, None));
    }

    let window_start = before_byte.saturating_sub(max_bytes as u64);
    // The byte before the window tells whether it starts with a whole record.
    let from = window_start.saturating_sub(1);
    let mut window = Vec::new();
    file.seek(SeekFrom::Start(from))
        .map_err(|error| error.to_string())?;
    let read = file.take(before_byte - from).read_to_end(&mut window);
    if read.map_err(|error| format!("Could not read transcript page: {error}"))? as u64
        != before_byte - from
    {
        return Err("Could not read transcript page: failed to fill whole buffer".to_owned());
    }
    let newline = |byte: &u8| *byte == b'\n';
    let first = match window.iter().position(newline) {
        _ if window_start == 0 => 0,
        Some(end) => end + 1,
        None => return Ok(page(Vec::new(), window_start, Some(TOO_LONG))),
    };
    let records = &window[first..];
    let end = records.iter().rposition(newline).map_or(0, |end| end + 1);
    // The newest record may stand there whole without its line break.
    let is_whole = before_byte == source_file_bytes
        && serde_json::from_slice::<serde_json::Value>(&records[end..]).is_ok();
    let records = if is_whole { records } else { &records[..end] };
    let Some((_, before_last)) = records.split_last() else {
        let reason = (window_start > 0).then_some(TOO_LONG);
        return Ok(page(Vec::new(), window_start, reason));
    };
    let mut ends = before_last.iter().enumerate().rev();
    let start = ends
        .by_ref()
        .filter(|(_, byte)| newline(byte))
        .nth(limit - 1)
        .map_or(0, |(end, _)| end + 1);
    let raw = std::str::from_utf8(&records[start..])
        .map_err(|error| format!("Transcript page is not UTF-8: {error}"))?;
    let entries = decode::conversation(provider, raw)?;
    Ok(page(entries, from + (first + start) as u64, None))
}
