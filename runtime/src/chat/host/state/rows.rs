//! The rows of a chat: messages stand alone, and the steps between them fold into one line.

use std::ops::Range;

use crate::chat::{
    facts::ChatState,
    frames::{ChatEnd, ChatLine, ChatOutline, ChatSpan, ChatTrail},
    items::{ChatBody, ChatItem, TurnEnd},
    steps::{ToolDetail, ToolKind, ToolState},
};

const LONG_TURN_MS: u64 = 30_000;
const BATCH_FILES: usize = 4;

impl ChatLine {
    fn at(index: usize) -> Self {
        Self {
            item: index as u32,
            ..Self::default()
        }
    }

    fn group(indices: &[usize]) -> Self {
        let mut row = Self::at(indices[0]);
        // A run of hundreds of tools still costs one range as it grows.
        for run in indices[1..].chunk_by(|a, b| *a + 1 == *b) {
            row.rest.push(ChatSpan {
                start: run[0] as u32,
                end: run[run.len() - 1] as u32 + 1,
            });
        }
        row
    }
}

pub(super) fn outline(
    previous: &mut Vec<ChatLine>,
    items: &[ChatItem],
    state: ChatState,
) -> Option<ChatOutline> {
    let next = rows(items, state);
    let from = previous
        .iter()
        .zip(&next)
        .take_while(|(a, b)| a == b)
        .count();
    if from == previous.len() && from == next.len() {
        return None;
    }
    *previous = next;
    Some(ChatOutline {
        from: from as u32,
        rows: previous[from..].to_vec(),
    })
}

pub(in super::super) fn rows(items: &[ChatItem], state: ChatState) -> Vec<ChatLine> {
    let mut rows = Vec::new();
    let mut start = 0;
    for (index, item) in items.iter().enumerate() {
        match item.body {
            ChatBody::Person { .. } | ChatBody::Note { .. } => {
                turn(items, start..index, true, &mut rows);
                rows.push(ChatLine::at(index));
            }
            ChatBody::Turn { .. } => turn(items, start..index, true, &mut rows),
            _ => continue,
        }
        start = index + 1;
    }
    let live = matches!(state, ChatState::Working | ChatState::Asking);
    turn(items, start..items.len(), !live, &mut rows);
    rows
}

fn answers(item: &ChatItem) -> bool {
    match &item.body {
        ChatBody::Text { text, .. } => !text.is_empty(),
        ChatBody::Tool { tool } if tool.state != ToolState::Asking => {
            matches!(&tool.detail, Some(ToolDetail::Plan { text }) if !text.is_empty())
        }
        _ => false,
    }
}

fn turn(items: &[ChatItem], range: Range<usize>, ended: bool, rows: &mut Vec<ChatLine>) {
    let first = rows.len();
    let last = if ended {
        range.clone().rfind(|&i| answers(&items[i]))
    } else {
        range.clone().last()
    };
    let mut work = Vec::new();
    let mut outputs = Vec::new();
    let mut sources = Vec::new();
    let mut reply = None;
    for i in range.clone() {
        let mut row = ChatLine::at(i);
        match &items[i].body {
            ChatBody::Text { text, live } => {
                row.live = !ended && *live;
                if text.is_empty() && !row.live {
                    continue;
                }
            }
            ChatBody::Tool { tool } if Some(i) == last && answers(&items[i]) => {
                row.live = !ended && tool.state.is_open();
            }
            ChatBody::Reasoning { text, .. } if text.is_empty() => continue,
            ChatBody::Reasoning { live: true, .. } if !ended => row.live = true,
            ChatBody::Reasoning { .. } | ChatBody::Tool { .. } => {
                work.push(i);
                continue;
            }
            ChatBody::CanvasFile { .. } | ChatBody::Pictures { .. } if ended => {
                outputs.push(row);
                continue;
            }
            ChatBody::Sources { sources: refs } => {
                if refs.is_empty() {
                    continue;
                }
                let inline = i > range.start && Some(i) < last && answers(&items[i - 1]);
                if ended && !inline {
                    sources.push(i);
                    continue;
                }
            }
            _ => {}
        }
        flush(items, &mut work, rows);
        if matches!(items[i].body, ChatBody::Text { .. } | ChatBody::Tool { .. }) {
            reply = Some(rows.len());
        }
        rows.push(row);
    }
    flush(items, &mut work, rows);
    if ended {
        rows.extend(outputs);
        if !sources.is_empty() {
            rows.push(ChatLine::group(&sources));
        }
        close(items, range.end, first, reply, rows);
    }
}

/// Says how a turn ended and how long it took: at its answer when that is the last row, else in a row
/// of its own, and only when there is something to say. The turn has the rows from `first` on, its
/// answer is the row `reply`, and its end is the item `at`.
fn close(
    items: &[ChatItem],
    at: usize,
    first: usize,
    reply: Option<usize>,
    rows: &mut Vec<ChatLine>,
) {
    let (how, ms) = match items.get(at).map(|item| &item.body) {
        Some(ChatBody::Turn { end, ms }) => (*end, *ms),
        _ => (TurnEnd::Done, 0),
    };
    let needs_footer = how != TurnEnd::Done || ms >= LONG_TURN_MS;
    let mut end = ChatEnd {
        how,
        ms: if ms >= LONG_TURN_MS { ms } else { 0 },
        separate: true,
    };
    let mut groups = (first..rows.len()).filter(|&i| rows[i].work.is_some());
    if (reply.is_some() || !needs_footer)
        && let Some(group) = groups.next()
        && groups.next().is_none()
    {
        let before = items[rows[group].item as usize].at;
        let after = reply
            .filter(|&i| i == group + 1 && rows[group].rest.is_empty())
            .map_or(0, |i| items[rows[i].item as usize].at);
        if let Some(trail) = &mut rows[group].work {
            if trail.steps > 0 {
                trail.ms = ms;
                end.ms = 0;
            } else if before > 0 && after > before && after - before <= ms {
                trail.ms = after - before;
            }
        }
    }
    if let Some(answer) = reply {
        if answer + 1 == rows.len() {
            end.separate = false;
            rows[answer].end = Some(end);
            return;
        }
    } else if !needs_footer {
        return;
    }
    rows.push(ChatLine {
        item: reply.map_or(at as u32, |i| rows[i].item),
        end: Some(end),
        ..ChatLine::default()
    });
}

fn flush(items: &[ChatItem], work: &mut Vec<usize>, rows: &mut Vec<ChatLine>) {
    if work.is_empty() {
        return;
    }
    let mut row = ChatLine::group(work);
    let mut trail = ChatTrail::default();
    let mut start = 0;
    let mut files = 0;
    for (index, &i) in work.iter().enumerate() {
        if let ChatBody::Tool { tool } = &items[i].body {
            trail.steps += 1;
            trail.helpers += u32::from(tool.kind == ToolKind::Agent);
            let mut asking = tool.state == ToolState::Asking;
            let mut failed = tool.state == ToolState::Failed;
            match &tool.detail {
                Some(ToolDetail::Agent { children, .. }) => {
                    asking |= children
                        .iter()
                        .any(|child| child.state == ToolState::Asking);
                    failed |= children
                        .iter()
                        .any(|child| child.state == ToolState::Failed);
                }
                Some(ToolDetail::Question { answers, .. }) if !answers.is_empty() => {
                    trail.decisions += 1;
                }
                Some(ToolDetail::Change { files: changed })
                    if tool.state == ToolState::Done
                        && matches!(tool.kind, ToolKind::Edit | ToolKind::Write) =>
                {
                    files += changed.len();
                    continue;
                }
                _ => {}
            }
            trail.asking |= asking;
            trail.failed += u32::from(failed && !asking);
        }
        if files >= BATCH_FILES {
            trail.batches.push(ChatSpan {
                start,
                end: index as u32,
            });
        }
        start = index as u32 + 1;
        files = 0;
    }
    if files >= BATCH_FILES {
        trail.batches.push(ChatSpan {
            start,
            end: work.len() as u32,
        });
    }
    row.work = Some(trail);
    rows.push(row);
    work.clear();
}
