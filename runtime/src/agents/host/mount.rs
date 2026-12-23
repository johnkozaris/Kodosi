//! Antigravity CLI takes plugins only from its own folder, so Kodosi puts its plugin there while it
//! runs. What somebody else put there stays.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use super::{ANTIGRAVITY_PLUGIN, Launcher, PLUGIN_NAME};

impl Launcher {
    /// Without its own folder nobody uses the agent yet, so only a start makes one.
    pub(super) fn mount_plugin(&self, starts: bool) -> io::Result<()> {
        let (source, target) = self.plugin_places();
        let used = starts || self.home.join(".gemini").is_dir();
        if !self.manages_home || !used || !source.join("plugin.json").is_file() {
            return Ok(());
        }
        if system::is_ours(&source, &target) {
            return system::update(&source, &target);
        }
        match fs::symlink_metadata(&target) {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                match system::make(&source, &target) {
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
                    made => made,
                }
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn unmount_plugin(&self) -> io::Result<()> {
        let (source, target) = self.plugin_places();
        if self.manages_home && system::is_ours(&source, &target) {
            system::remove(&target)
        } else {
            Ok(())
        }
    }

    fn plugin_places(&self) -> (PathBuf, PathBuf) {
        let source = self.notes.join(ANTIGRAVITY_PLUGIN);
        let source = kodosi_os::fs::canonicalize(&source).unwrap_or(source);
        let plugins = self.home.join(".gemini").join("config").join("plugins");
        (source, plugins.join(PLUGIN_NAME))
    }
}

/// A link to the plugin.
#[cfg(unix)]
mod system {
    use super::*;

    pub(super) fn is_ours(source: &Path, target: &Path) -> bool {
        fs::read_link(target).is_ok_and(|link| link == source)
    }

    pub(super) fn make(source: &Path, target: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(source, target)
    }

    pub(super) fn update(_source: &Path, _target: &Path) -> io::Result<()> {
        Ok(())
    }

    pub(super) fn remove(target: &Path) -> io::Result<()> {
        fs::remove_file(target)
    }
}

/// A copy of the plugin, which names its source, because a link needs more rights on Windows.
#[cfg(windows)]
mod system {
    use super::*;

    const MARKER: &str = ".kodosi-managed";

    pub(super) fn is_ours(source: &Path, target: &Path) -> bool {
        fs::symlink_metadata(target).is_ok_and(|found| found.is_dir())
            && fs::read_to_string(target.join(MARKER))
                .is_ok_and(|owner| owner.trim() == source.to_string_lossy())
    }

    pub(super) fn make(source: &Path, target: &Path) -> io::Result<()> {
        fs::create_dir(target)?;
        let owner = source.to_string_lossy();
        let made = kodosi_os::fs::write_private(&target.join(MARKER), owner.as_bytes())
            .and_then(|()| update(source, target));
        if made.is_err() {
            drop(fs::remove_dir_all(target));
        }
        made
    }

    pub(super) fn update(source: &Path, target: &Path) -> io::Result<()> {
        for entry in fs::read_dir(target)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == MARKER || source.join(&name).exists() {
                continue;
            }
            if entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            } else {
                fs::remove_file(entry.path())?;
            }
        }
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            let (from, to) = (entry.path(), target.join(entry.file_name()));
            if entry.file_type()?.is_dir() {
                fs::create_dir_all(&to)?;
                update(&from, &to)?;
                continue;
            }
            let bytes = fs::read(&from)?;
            if fs::read(&to).ok().as_ref() != Some(&bytes) {
                kodosi_os::fs::write_private(&to, &bytes)?;
            }
        }
        Ok(())
    }

    pub(super) fn remove(target: &Path) -> io::Result<()> {
        fs::remove_dir_all(target)
    }
}
