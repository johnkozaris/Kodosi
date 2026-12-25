//! How the files of every provider are opened and read, within limits and never through a link.

use std::{
    fs::{DirEntry, File},
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use crate::provider::Provider;

pub(super) const MAX_DIRECTORY_ENTRIES: usize = 4_096;

pub(super) fn canonical_directory(value: &str) -> Result<PathBuf, String> {
    let path = Path::new(value);
    if value.is_empty()
        || value.len() > 4_096
        || value.chars().any(char::is_control)
        || !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
    {
        return Err(
            "Working directory must be a bounded absolute path without parent traversal".to_owned(),
        );
    }
    let canonical = kodosi_os::fs::canonicalize(path)
        .map_err(|error| format!("Working directory unavailable: {error}"))?;
    if !canonical.is_dir() {
        return Err("Working directory is not a directory".to_owned());
    }
    Ok(canonical)
}

pub(super) fn conversation_id(value: &str) -> Result<String, String> {
    let id = uuid::Uuid::parse_str(value)
        .map_err(|_| "Conversation ID must be a canonical UUID".to_owned())?;
    if id.is_nil()
        || id
            .hyphenated()
            .encode_lower(&mut uuid::Uuid::encode_buffer())
            != value
    {
        return Err("Conversation ID must be a canonical nonzero UUID".to_owned());
    }
    Ok(value.to_owned())
}

fn provider_home(provider: Provider) -> Result<(&'static str, &'static str), String> {
    provider
        .agent()
        .known()
        .home
        .ok_or_else(|| "This agent keeps no conversations".to_owned())
}

pub(super) fn provider_root(home: &Path, provider: Provider) -> Result<PathBuf, String> {
    let (_, variable) = provider_home(provider)?;
    resolve_provider_root(home, provider, std::env::var_os(variable).as_deref())
}

pub(super) fn resolve_provider_root(
    home: &Path,
    provider: Provider,
    configured: Option<&std::ffi::OsStr>,
) -> Result<PathBuf, String> {
    let (folder, _) = provider_home(provider)?;
    let root = configured
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(folder), PathBuf::from);
    let value = root.to_str().ok_or("Provider root must be UTF-8")?;
    if !root.is_absolute()
        || value.len() > 4096
        || value.chars().any(char::is_control)
        || root.components().any(|part| part == Component::ParentDir)
    {
        return Err(
            "Provider root must be a bounded absolute path without parent traversal".to_owned(),
        );
    }
    Ok(root)
}

/// What a folder holds, as far as Kodosi looks.
pub(super) fn listed(folder: &Path) -> impl Iterator<Item = DirEntry> + use<> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    entries.take(MAX_DIRECTORY_ENTRIES).flatten()
}

pub(super) fn open_directory(root: &Path, name: &str) -> Result<File, String> {
    let root = kodosi_os::fs::open_dir(root)
        .map_err(|error| format!("Provider history unavailable: {error}"))?;
    kodosi_os::fs::open_dir_beneath(&root, name)
        .map_err(|error| format!("Provider history directory unavailable: {error}"))
}

pub(super) fn open_file(directory: &File, name: &str) -> Result<File, String> {
    kodosi_os::fs::open_file_beneath(directory, name)
        .map_err(|error| format!("Provider file unavailable: {error}"))
}

/// At most this many bytes from where the file stands.
pub(super) fn read(file: &mut File, most: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The last bytes of a file, and whether they are all of it.
pub(super) fn read_end(file: &mut File, most: u64) -> io::Result<(Vec<u8>, bool)> {
    let start = file.metadata()?.len().saturating_sub(most);
    file.seek(SeekFrom::Start(start))?;
    Ok((read(file, most)?, start == 0))
}

pub(super) fn lines(bytes: &[u8]) -> impl DoubleEndedIterator<Item = &[u8]> {
    bytes.split(|byte| *byte == b'\n')
}

pub(super) fn record(line: &[u8]) -> Option<Value> {
    serde_json::from_slice(line).ok()
}

pub(super) fn is_in(group: u32, pid: u32) -> bool {
    pid == group || kodosi_pty::process_group(pid) == Some(group)
}

pub(super) fn bounded(label: &str, value: usize, maximum: usize) -> Result<usize, String> {
    if value == 0 || value > maximum {
        return Err(format!("{label} must be between 1 and {maximum}"));
    }
    Ok(value)
}

pub(super) fn timestamp(value: SystemTime) -> Option<String> {
    time::UtcDateTime::from(value)
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}
