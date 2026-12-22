//! What the entry of one session says about it.

use std::collections::BTreeSet;

use crate::{
    network::TerminalStatus,
    protocol::{ConnectionState, SessionEntry, SessionKind, SessionStatus},
};

pub(super) fn connected(entry: &SessionEntry) -> bool {
    matches!(
        entry.connection_state,
        ConnectionState::Local | ConnectionState::Connected
    )
}

pub(super) fn reads_title(entry: &SessionEntry) -> bool {
    connected(entry) && entry.status == SessionStatus::Running
}

pub(super) fn calls(entry: &SessionEntry) -> bool {
    entry.is_owner || connected(entry)
}

pub(super) fn reported_by_host(entry: &SessionEntry) -> bool {
    entry.kind == SessionKind::Remote && entry.is_owner
}

pub(super) fn reachable(entry: &SessionEntry) -> bool {
    !matches!(
        entry.status,
        SessionStatus::Offline | SessionStatus::Reconnecting
    )
}

pub(super) fn forget_stale_title(entry: &mut SessionEntry, shared: Option<&TerminalStatus>) {
    if shared.is_some_and(|status| status.program != entry.title_program) {
        entry.title = None;
        entry.title_program = None;
    }
}

pub(super) fn works(entry: &SessionEntry) -> bool {
    entry.status != SessionStatus::Closing
        && entry.program_status.as_ref().map_or_else(
            || {
                reads_title(entry)
                    && entry
                        .title
                        .as_deref()
                        .is_some_and(crate::terminal::title_spins)
            },
            |status| status.state == crate::terminal::ProgramState::Working,
        )
}

pub(super) fn waits(entry: &SessionEntry) -> Option<crate::terminal::Waiting> {
    let closing = entry.status == SessionStatus::Closing;
    entry
        .program_status
        .as_ref()
        .and_then(|status| status.state.waiting(closing))
}

// Without matching owner and computer, a session from anyone else could take this one's place.
pub(super) fn continues(
    entry: &SessionEntry,
    id: &str,
    owner: Option<&str>,
    host: Option<&str>,
) -> bool {
    entry.restored_from.as_deref() == Some(id)
        && (entry.kind == SessionKind::Local
            || entry.owner_user_id.as_deref() == owner && entry.host_device_id.as_deref() == host)
}

pub(super) fn keep_newest<T>(items: &mut Vec<T>, id: impl Fn(&T) -> &str) {
    let mut newest = BTreeSet::new();
    items.reverse();
    items.retain(|item| newest.insert(id(item).to_owned()));
    items.reverse();
}

pub(super) fn show_program(entry: &mut SessionEntry) {
    entry.working = works(entry);
    entry.waiting = waits(entry);
    entry.activity = activity(entry);
}

pub(super) fn activity(entry: &SessionEntry) -> Option<String> {
    entry
        .program_status
        .as_ref()
        .and_then(crate::terminal::ProgramStatus::caption)
        .or_else(|| {
            entry
                .title
                .as_deref()
                .and_then(crate::terminal::title_words)
                .filter(|words| *words != entry.name)
        })
}
