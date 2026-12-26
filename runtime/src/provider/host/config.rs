//! The settings files of a provider, and which of them a person can edit.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use crate::provider::{ConfigFile, Provider, ProviderInfo};

pub(super) fn inspect(
    state_root: &Path,
    provider: Provider,
    directory: Option<&Path>,
    executable: Option<PathBuf>,
) -> ProviderInfo {
    let (folder, file, local) = match provider {
        Provider::Claude => (".claude", "settings.json", Some("settings.local.json")),
        Provider::Codex => (".codex", "config.toml", None),
        Provider::Copilot => (
            ".github/copilot",
            "settings.json",
            Some("settings.local.json"),
        ),
    };
    let mut paths = vec![(text!("User settings"), state_root.join(file), true)];
    if let Some(directory) = directory {
        let settings = directory.join(folder);
        paths.push((text!("Folder settings"), settings.join(file), true));
        if let Some(local) = local {
            paths.push((text!("Local folder settings"), settings.join(local), true));
        }
    }
    #[cfg(target_os = "macos")]
    if provider == Provider::Claude {
        paths.push((
            text!("Managed settings"),
            PathBuf::from("/Library/Application Support/ClaudeCode/managed-settings.json"),
            false,
        ));
    }
    let mut unavailable = false;
    let files = paths
        .into_iter()
        .map(|(label, path, allow_edit)| {
            let found = fs::metadata(&path);
            let exists = found.as_ref().is_ok_and(fs::Metadata::is_file);
            let readable = exists && kodosi_os::fs::can_read(&path);
            unavailable |= match found {
                Ok(_) => !readable,
                Err(error) => error.kind() != ErrorKind::NotFound,
            };
            let editable = readable && allow_edit && kodosi_os::fs::can_write(&path);
            let path = if readable {
                kodosi_os::fs::canonicalize(&path).unwrap_or(path)
            } else {
                path
            };
            ConfigFile {
                label,
                path: path.to_string_lossy().into_owned(),
                exists,
                editable,
            }
        })
        .collect();
    let executable = executable.map(|path| path.to_string_lossy().into_owned());
    let message = if executable.is_none() {
        Some(provider.agent().not_installed())
    } else {
        unavailable.then(|| text!("Kodosi cannot open some of these settings files."))
    };
    ProviderInfo {
        provider,
        executable,
        files,
        message,
    }
}
