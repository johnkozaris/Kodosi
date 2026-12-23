//! The entry of one session: how it is put together, and what it says.

use std::collections::BTreeSet;

use crate::{
    protocol::{ConnectionState, Joined, SessionEntry, SessionKind, SessionSign, SessionStatus},
    terminal::{
        BlockedKind, ProgramState, ProgramStatus, TerminalMetadata, Waiting, title_spins,
        title_words,
    },
};

/// Puts what a session says about itself into an entry that tells already where the session is.
pub(super) fn describe(entry: &mut SessionEntry, record: TerminalMetadata) {
    let owner = entry.is_owner;
    entry.connected_users = record.connected_users;
    entry.working_dir = record.directory;
    entry.repository_dir = record.repository_dir;
    entry.title = record.title;
    entry.program_live = crate::agents::live_of(
        record.program.as_deref(),
        record.face,
        record.settings.as_deref(),
    );
    entry.program = record.program;
    entry.program_account = record.account;
    entry.program_settings = record.settings.map(|settings| *settings);
    entry.program_pending = record.pending.map(|pending| *pending);
    entry.program_status = record.status;
    entry.context = record.context;
    entry.shows_screen = owner && entry.kind == SessionKind::Remote && record.screen_available;
    entry.canvas = record.canvas.map(|canvas| crate::canvas::Canvas {
        screen: canvas.screen.filter(|_| owner),
        desktop_revision: canvas.desktop_revision.filter(|_| owner),
        ..*canvas
    });
    entry.face = record.face;
    entry.helpers = record.helpers;
    entry.look = record.look;
    entry.stopped = record.stopped;
    entry.changes = record.changes;
    let status = entry.program_status.as_ref();
    let closing = entry.status == SessionStatus::Closing;
    entry.waiting = status.and_then(|status| status.state.waiting(closing));
    entry.activity = activity(entry);
    entry.working = !closing && works(entry);
}

fn works(entry: &SessionEntry) -> bool {
    match &entry.program_status {
        Some(status) => status.state == ProgramState::Working,
        None => reads_title(entry) && entry.title.as_deref().is_some_and(title_spins),
    }
}

/// What its program does, in the program's own words.
fn activity(entry: &SessionEntry) -> Option<String> {
    let status = entry.program_status.as_ref();
    status.and_then(ProgramStatus::caption).or_else(|| {
        let title = entry.title.as_deref().and_then(title_words);
        title.filter(|words| *words != entry.name)
    })
}

/// What a session waits for shows until somebody answers. The rest shows until the person saw it.
pub(super) fn sign(entry: &SessionEntry) -> Option<SessionSign> {
    let kind = || entry.program_status.as_ref()?.kind;
    match entry.waiting {
        Some(Waiting::Blocked) => Some(match kind() {
            Some(BlockedKind::Question) => SessionSign::Question,
            Some(BlockedKind::Auth) => SessionSign::Key,
            Some(BlockedKind::Permission) | None => SessionSign::Hand,
        }),
        _ if !entry.attention && !entry.unread => None,
        Some(Waiting::Done) => Some(SessionSign::Done),
        Some(Waiting::Error) => Some(SessionSign::Failed),
        None => Some(SessionSign::Changed),
    }
}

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

/// Somebody else who looks at a session now and did not before.
pub(super) fn newcomer(before: &[String], now: &[String], me: Option<&str>) -> Option<Joined> {
    let new = |user: &&String| !before.contains(user) && Some(user.as_str()) != me;
    now.iter().find(new).map(|user| Joined {
        user_id: user.clone(),
        at: crate::identity::now_ms(),
    })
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
