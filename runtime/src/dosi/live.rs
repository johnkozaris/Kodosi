//! The words that another computer writes now, before they are in the log.

use std::{collections::HashSet, mem::discriminant};

use super::{DosiBody, DosiItem, DosiLive, DosiToolStatus, conversation::MAX_TEXT_BYTES};

pub(super) const MAX_LIVE_ITEMS: usize = 32;

pub(super) const fn growing(body: &DosiBody) -> Option<&String> {
    match body {
        DosiBody::Text {
            text, live: true, ..
        }
        | DosiBody::Reasoning {
            text, live: true, ..
        } => Some(text),
        _ => None,
    }
}

pub(super) const fn growing_mut(body: &mut DosiBody) -> Option<&mut String> {
    match body {
        DosiBody::Text {
            text, live: true, ..
        }
        | DosiBody::Reasoning {
            text, live: true, ..
        } => Some(text),
        _ => None,
    }
}

pub(super) const fn unfinished(body: &DosiBody) -> bool {
    growing(body).is_some()
        || matches!(
            body,
            DosiBody::Tool {
                status: DosiToolStatus::Running,
                ..
            }
        )
}

/// Takes an update and returns the items that it changed. One that does not follow what is shown
/// changes nothing.
pub(super) fn take(shown: &mut Vec<DosiItem>, live: DosiLive) -> Option<Vec<DosiItem>> {
    let ids = live.items.iter().map(|entry| entry.item.id.as_str());
    if ids.collect::<HashSet<_>>().len() != live.items.len() {
        return None;
    }
    let mut next = shown.clone();
    let mut changed = Vec::new();
    for entry in live.items {
        let mut item = entry.item;
        if item.turn != live.turn || !unfinished(&item.body) {
            return None;
        }
        let known = next.iter().position(|old| old.id == item.id);
        if let Some(from) = entry.from {
            let old = &next[known?];
            let had = growing(&old.body)?;
            if old.turn != live.turn
                || discriminant(&old.body) != discriminant(&item.body)
                || had.len() != usize::try_from(from).ok()?
            {
                return None;
            }
            growing_mut(&mut item.body)?.insert_str(0, had);
        }
        if growing(&item.body).is_some_and(|text| text.len() > MAX_TEXT_BYTES) {
            return None;
        }
        match known {
            Some(at) if next[at] == item => continue,
            Some(at) => next[at] = item.clone(),
            None => next.push(item.clone()),
        }
        changed.push(item);
    }
    if next.len() > MAX_LIVE_ITEMS {
        return None;
    }
    *shown = next;
    Some(changed)
}
