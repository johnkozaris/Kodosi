//! The sessions as a person sees them in the list: by computer, then by folder.

use std::collections::{BTreeMap, HashMap};

use super::order::Ranks;
use crate::{
    names,
    protocol::{
        SessionComputer, SessionEntry, SessionFolder, SessionKind, SessionOwner, SessionStatus,
    },
};

const HERE: &str = "local";

/// The other computer that a session is on, and nothing for this one.
pub(in crate::runtime) fn device_of(entry: &SessionEntry) -> Option<&str> {
    let device = entry.host_device_id.as_deref();
    device.filter(|_| entry.kind == SessionKind::Remote)
}

/// The repository that a session works in, or else the folder.
fn directory_of(entry: &SessionEntry) -> Option<&str> {
    let folder = entry.repository_dir.as_deref();
    folder.or(entry.working_dir.as_deref())
}

/// The folder that a session stands under, on its computer.
pub(in crate::runtime) fn folder_of(entry: &SessionEntry) -> String {
    folder_id(device_of(entry), directory_of(entry))
}

fn folder_id(device: Option<&str>, directory: Option<&str>) -> String {
    format!(
        "{}:{}",
        device.unwrap_or(HERE),
        directory.unwrap_or_default()
    )
}

/// Whether a folder is on this device, or on this computer when no device is named.
pub(in crate::runtime) fn is_on(folder: &str, device: Option<&str>) -> bool {
    let place = folder.split_once(':').map(|(place, _)| place);
    place == Some(device.unwrap_or(HERE))
}

type Folders<'a> = BTreeMap<Option<&'a str>, Vec<&'a SessionEntry>>;

/// All computers that have a session to show: this one, then the person's others, then those of
/// friends.
pub(in crate::runtime) fn computers(
    sessions: &[SessionEntry],
    ranks: &Ranks<'_>,
) -> Vec<SessionComputer> {
    let mut found = BTreeMap::<Option<&str>, Folders<'_>>::new();
    for entry in sessions {
        if !entry.hidden && entry.status != SessionStatus::Closing {
            let folders = found.entry(device_of(entry)).or_default();
            folders.entry(directory_of(entry)).or_default().push(entry);
        }
    }
    let mut computers = found
        .into_iter()
        .filter_map(|(device, folders)| computer(device, folders, ranks))
        .collect::<Vec<_>>();
    give_titles(&mut computers);
    computers.sort_by(|left, right| {
        let place =
            |computer: &SessionComputer| (computer.owner.is_some(), computer.device_id.is_some());
        let title = |computer: &SessionComputer| computer.title.clone().unwrap_or_default();
        place(left)
            .cmp(&place(right))
            .then_with(|| names::in_order(&title(left), &title(right)))
            .then_with(|| left.device_id.cmp(&right.device_id))
    });
    computers
}

fn computer(
    device: Option<&str>,
    folders: Folders<'_>,
    ranks: &Ranks<'_>,
) -> Option<SessionComputer> {
    let first = *folders.values().flatten().next()?;
    let mut sessions = folders.values().flatten();
    let away = device.is_some() && sessions.all(|entry| entry.status == SessionStatus::Offline);
    let owner = device.is_some() && !first.is_owner;
    let owner = owner.then(|| SessionOwner {
        user_id: first.owner_user_id.clone().unwrap_or_default(),
        name: first.owner_name.clone().unwrap_or_default(),
    });
    let mut folders = folders
        .into_iter()
        .map(|(directory, sessions)| {
            folder(folder_id(device, directory), directory, sessions, ranks)
        })
        .collect::<Vec<_>>();
    // Until the person arranges them they stand by their path, and the one without a path is last.
    folders.sort_by_key(|folder| (folder.directory.is_none(), ranks.folder(&folder.id)));
    Some(SessionComputer {
        device_id: device.map(str::to_owned),
        name: first.host_name.clone().filter(|_| device.is_some()),
        title: None,
        can_start: owner.is_none() && !away,
        owner,
        away,
        folders,
    })
}

fn folder(
    id: String,
    directory: Option<&str>,
    mut sessions: Vec<&SessionEntry>,
    ranks: &Ranks<'_>,
) -> SessionFolder {
    let with_agent = sessions.iter().filter(|entry| entry.program.is_some());
    let newest = with_agent.max_by(|left, right| left.id.cmp(&right.id));
    let like = newest.map(|entry| entry.id.clone());
    let repository = sessions.iter().any(|entry| entry.repository_dir.is_some());
    sessions.sort_by_key(|entry| (ranks.session(&entry.id, &id), entry.id.as_str()));
    SessionFolder {
        name: directory.map(|path| crate::terminal::folder_name(path).to_owned()),
        directory: directory.map(str::to_owned),
        repository,
        like,
        session_ids: sessions.into_iter().map(|entry| entry.id.clone()).collect(),
        id,
    }
}

/// A friend's computer goes by the friend, and by its own name too when the friend has more here.
fn give_titles(computers: &mut [SessionComputer]) {
    let mut of_friends = HashMap::<String, usize>::new();
    for owner in computers
        .iter()
        .filter_map(|computer| computer.owner.as_ref())
    {
        *of_friends.entry(owner.user_id.clone()).or_default() += 1;
    }
    for computer in computers {
        computer.title = match (&computer.owner, &computer.name) {
            (Some(owner), Some(name)) if of_friends[&owner.user_id] > 1 => {
                Some(format!("{} · {name}", owner.name))
            }
            (Some(owner), _) => Some(owner.name.clone()),
            (None, name) => name.clone(),
        };
    }
}
