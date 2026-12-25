//! Where the browsers of this computer keep their profiles, and which of them stay.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use shared_browser::profile_cache;
use uuid::Uuid;

/// The profile with the person's sign-ins. A new name would leave the ones on every computer behind.
pub(super) const KEPT: &str = "person";

pub(super) fn folder(data_root: &Path) -> PathBuf {
    data_root.join("browser").join("profiles")
}

/// Gives the profile of a session, with what the engine cached for it, to the session that
/// continues it.
pub(super) fn hand_over(data_root: &Path, from: Uuid, to: Uuid) {
    let [earlier, next] = [from, to].map(|id| folder(data_root).join(id.to_string()));
    let caches = profile_cache(&earlier).zip(profile_cache(&next));
    for (from, to) in std::iter::once((earlier, next)).chain(caches) {
        let there = from.symlink_metadata().is_ok_and(|found| found.is_dir());
        if there && !to.exists() {
            drop(std::fs::rename(&from, &to));
        }
    }
}

/// Removes in their own time the profiles of the sessions that do not return, and what drawing a
/// document left.
pub(crate) fn keep_profiles(data_root: &Path, returning: &HashSet<Uuid>) {
    let within = |folder: PathBuf| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let profiles = folder(data_root);
    let caches = profile_cache(&profiles);
    let of_sessions = std::iter::once(profiles)
        .chain(caches)
        .flat_map(within)
        .filter(|entry| {
            let name = entry.file_name();
            let session = name.to_str().and_then(|name| Uuid::parse_str(name).ok());
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && session.is_some_and(|id| !returning.contains(&id))
        });
    let left = of_sessions.chain(within(data_root.join("render")));
    let left = left.map(|entry| entry.path()).collect::<Vec<_>>();
    if left.is_empty() {
        return;
    }
    let removing = std::thread::Builder::new().name("kodosi-profiles".into());
    drop(removing.spawn(move || {
        for folder in left {
            drop(std::fs::remove_dir_all(folder));
        }
    }));
}
