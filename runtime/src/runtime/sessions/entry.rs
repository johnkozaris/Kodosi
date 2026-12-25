//! The entry of one session: how it is put together, and what it says.

use std::collections::BTreeSet;

use crate::{
    agents::SessionFace,
    protocol::{
        ConnectionState, Joined, SessionCondition, SessionEntry, SessionKind, SessionShown,
        SessionSign, SessionStatus,
    },
    terminal::{
        BlockedKind, PlaceKind, ProgramState, ProgramStatus, TerminalMetadata, Waiting,
        title_spins, title_words,
    },
    text::Text,
};

/// Puts what a session says about itself into an entry that tells already where the session is.
pub(in crate::runtime) fn describe(entry: &mut SessionEntry, record: TerminalMetadata) {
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

/// What its program does, in the program's own words. Copilot puts the name of its conversation before
/// them, and its own after them.
fn activity(entry: &SessionEntry) -> Option<String> {
    let status = entry.program_status.as_ref();
    status.and_then(ProgramStatus::caption).or_else(|| {
        let title = entry.title.as_deref().and_then(title_words)?;
        let known = [entry.name.as_str(), "GitHub Copilot"];
        let words = title.split(" - ").filter(|part| !known.contains(part));
        Some(words.collect::<Vec<_>>().join(" - ")).filter(|words| !words.is_empty())
    })
}

/// What a session waits for shows until somebody answers. The rest shows until the person saw it.
pub(in crate::runtime) fn sign(entry: &SessionEntry) -> Option<SessionSign> {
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

/// Adds what a person can do with the session now and how it reads, once all else of its entry is
/// known. `online` says whether this device reaches the server.
pub(in crate::runtime) fn show(entry: &mut SessionEntry, online: bool) {
    entry.shown = shown(entry, online);
    if !entry.shown.has_private_desktop {
        entry.window = None;
    }
}

fn shown(entry: &SessionEntry, online: bool) -> SessionShown {
    let remote = entry.kind == SessionKind::Remote;
    let blocked = entry.connection_state == ConnectionState::Blocked;
    let offline = entry.status == SessionStatus::Offline;
    let closing = entry.status == SessionStatus::Closing;
    let connected = connected(entry);
    let running = entry.status == SessionStatus::Running;
    let can_control = connected && running;
    let chat = entry.shown_face == SessionFace::Chat;
    let unreachable = remote && !online && !blocked;
    let cut_off = entry.connection_state == ConnectionState::Offline;
    let troubled = blocked || offline || (cut_off && entry.message.is_some());
    let host_label = host_label(entry);
    let status_label = if unreachable {
        text!("Offline")
    } else {
        status_label(entry, &host_label)
    };
    let reconnecting = entry.status == SessionStatus::Reconnecting;
    let wrong = unreachable || troubled || reconnecting;
    // What a person typed did not go in. A session that is not open says why in the card in its place.
    let unsent = entry.message.as_ref().filter(|_| connected);
    let condition = if wrong || closing {
        // Its computer stands above it in the list.
        let words = if offline {
            text!("Offline")
        } else {
            status_label.clone()
        };
        Some(SessionCondition { words, wrong })
    } else {
        unsent.map(|words| SessionCondition {
            words: words.clone(),
            wrong: true,
        })
    };
    let notice = if connected && (unreachable || offline) {
        Some(status_label.clone())
    } else {
        unsent.cloned()
    };
    let host_line = if offline || unreachable {
        Some(status_label.clone())
    } else if connected {
        entry.direct.then(|| text!("Straight connection"))
    } else {
        Some(
            entry
                .message
                .clone()
                .unwrap_or_else(|| status_label.clone()),
        )
    };
    let program = entry.program.as_deref();
    let has_agent = program.is_some_and(crate::agents::is_agent_name);
    // A session that is listed but not open here still says what its agent does.
    let reports = running && condition.is_none() && has_agent;
    SessionShown {
        is_connected: connected,
        can_open: !closing && !blocked,
        can_control,
        can_close: can_control || (remote && !unreachable && !blocked && (running || offline)),
        can_leave: !entry.is_owner && entry.project_id.is_none(),
        can_ask: if entry.dosi {
            connected
        } else {
            can_control && has_agent
        },
        can_mention: has_agent && running && !blocked && !entry.hidden && !entry.stopped,
        offers_continue: entry.stopped && can_control && !entry.working,
        can_switch_face: entry.face.is_some() || chat,
        shows_chat: connected && chat,
        shows_chat_progress: chat && (entry.starting_chat || closing),
        waits_for_connection: remote
            && connected
            && !unreachable
            && (entry.status == SessionStatus::Reconnecting || entry.stalled),
        host_offline: remote && offline,
        unreachable,
        is_troubled: troubled,
        has_private_desktop: entry.is_owner
            && can_control
            && !entry.stalled
            && entry.shared_with.is_empty()
            && entry.project_id.is_none(),
        host_label: Some(host_label),
        status_label: Some(status_label),
        condition,
        notice,
        host_line,
        place_label: entry.context.as_ref().and_then(|context| {
            let place = context.place.as_ref()?;
            let name = place.name.as_str();
            Some(match place.kind {
                PlaceKind::Remote => text!("On {place}", place = name),
                PlaceKind::Container => text!("In the container {place}", place = name),
                PlaceKind::Vm => text!("In the virtual machine {place}", place = name),
            })
        }),
        folder_name: entry
            .working_dir
            .as_deref()
            .map(crate::paths::name)
            .map(str::to_owned),
        summary: entry.activity.clone().filter(|_| reports),
    }
}

/// This computer, as a person calls it.
pub(in crate::runtime) fn this_computer() -> Text {
    if cfg!(target_os = "macos") {
        text!("This Mac")
    } else {
        text!("This computer")
    }
}

/// The computer that the session runs on, as a person calls it.
fn host_label(entry: &SessionEntry) -> Text {
    if entry.kind == SessionKind::Local {
        return this_computer();
    }
    let name = entry.host_name.as_deref().or(entry.owner_name.as_deref());
    name.map_or_else(|| text!("Remote computer"), Text::verbatim)
}

fn status_label(entry: &SessionEntry, host: &Text) -> Text {
    match (entry.connection_state, entry.status) {
        (ConnectionState::Blocked, _) => text!("No access"),
        (_, SessionStatus::Offline) => text!("{computer} is offline", computer = host),
        (ConnectionState::Offline, _) => text!("Not connected"),
        (ConnectionState::Connecting, _) => text!("Connecting"),
        (_, SessionStatus::Running) => text!("Running"),
        (_, SessionStatus::Reconnecting) => text!("Reconnecting"),
        (_, SessionStatus::Closing) => text!("Closing"),
    }
}

pub(in crate::runtime) fn connected(entry: &SessionEntry) -> bool {
    matches!(
        entry.connection_state,
        ConnectionState::Local | ConnectionState::Connected
    )
}

pub(in crate::runtime) fn reads_title(entry: &SessionEntry) -> bool {
    connected(entry) && entry.status == SessionStatus::Running
}

pub(in crate::runtime) fn calls(entry: &SessionEntry) -> bool {
    entry.is_owner || connected(entry)
}

pub(in crate::runtime) fn reported_by_host(entry: &SessionEntry) -> bool {
    entry.kind == SessionKind::Remote && entry.is_owner
}

pub(in crate::runtime) fn reachable(entry: &SessionEntry) -> bool {
    !matches!(
        entry.status,
        SessionStatus::Offline | SessionStatus::Reconnecting
    )
}

/// Somebody else who looks at a session now and did not before.
pub(in crate::runtime) fn newcomer(
    before: &[String],
    now: &[String],
    me: Option<&str>,
) -> Option<Joined> {
    let new = |user: &&String| !before.contains(user) && Some(user.as_str()) != me;
    now.iter().find(new).map(|user| Joined {
        user_id: user.clone(),
        at: crate::clock::now_ms(),
    })
}

// Without matching owner and computer, a session from anyone else could take this one's place.
pub(in crate::runtime) fn continues(
    entry: &SessionEntry,
    id: &str,
    owner: Option<&str>,
    host: Option<&str>,
) -> bool {
    entry.restored_from.as_deref() == Some(id)
        && (entry.kind == SessionKind::Local
            || entry.owner_user_id.as_deref() == owner && entry.host_device_id.as_deref() == host)
}

pub(in crate::runtime) fn keep_newest<T>(items: &mut Vec<T>, id: impl Fn(&T) -> &str) {
    let mut newest = BTreeSet::new();
    items.reverse();
    items.retain(|item| newest.insert(id(item).to_owned()));
    items.reverse();
}
