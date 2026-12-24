//! How much of a long text is kept, and where it is cut.

use super::{MOST_OUTPUT, MOST_TEXT};
use crate::chat::frames::ChatClip;

pub(super) fn start_of(text: &str, most: usize) -> &str {
    &text[..text.floor_char_boundary(most)]
}

pub(super) fn joined<'a>(
    parts: impl Iterator<Item = &'a str>,
    separator: &str,
    most: usize,
) -> String {
    let mut result = String::new();
    for part in parts.filter(|part| !part.is_empty()) {
        if !result.is_empty() {
            result.push_str(start_of(separator, most - result.len()));
        }
        let room = most - result.len();
        result.push_str(start_of(part, room));
        if part.len() >= room {
            break;
        }
    }
    result
}

/// Adds what has room, and says what that is.
pub(super) fn append<'a>(text: &mut String, more: &'a str) -> &'a str {
    let more = start_of(more, MOST_TEXT.saturating_sub(text.len()));
    text.push_str(more);
    more
}

const BREAK: &str = "\n…\n";

pub(super) fn ends(text: &str, budget: usize) -> (&str, &str) {
    let head = start_of(text, budget * 3 / 5);
    let tail = text.ceil_char_boundary(text.len() - (budget - head.len()));
    (head, &text[tail..])
}

pub(super) fn append_output(output: &mut String, more: &str) -> Option<ChatClip> {
    if more.len() > 2 * MOST_OUTPUT {
        output.push_str(start_of(more, MOST_OUTPUT));
        output.push_str(&more[more.ceil_char_boundary(more.len() - MOST_OUTPUT)..]);
    } else {
        output.push_str(more);
    }
    if output.len() <= MOST_OUTPUT {
        return None;
    }
    let (head, tail) = ends(output, MOST_OUTPUT - BREAK.len());
    let clip = ChatClip {
        head: units(head),
        tail: units(tail),
        separator: BREAK.to_owned(),
    };
    output.replace_range(head.len()..output.len() - tail.len(), BREAK);
    Some(clip)
}

pub(super) fn ends_of(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let Some(budget) = most.checked_sub(BREAK.len()) else {
        return start_of(text, most).to_owned();
    };
    let (head, tail) = ends(text, budget);
    format!("{head}{BREAK}{tail}")
}

pub(super) fn units(text: &str) -> u32 {
    text.encode_utf16().count() as u32
}
