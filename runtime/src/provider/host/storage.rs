//! How the files of every provider are opened and read, within limits and never through a link.

use std::{
    fs::{DirEntry, File},
    io::{self, Read as _, Seek as _, SeekFrom},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

use serde_json::Value;

use crate::{Error, Result, check::invalid, provider::Provider};

pub(super) const MAX_DIRECTORY_ENTRIES: usize = 4_096;

/// The agent keeps this in a form that Kodosi does not know.
pub(super) fn unknown(form: impl ToString) -> Error {
    Error::Other(form.to_string())
}

pub(super) fn canonical_directory(value: &str) -> Result<PathBuf> {
    let path = Path::new(value);
    if value.is_empty()
        || value.len() > 4_096
        || value.chars().any(char::is_control)
        || !path.is_absolute()
        || path.components().any(|part| part == Component::ParentDir)
    {
        return invalid(
            "Working directory must be a bounded absolute path without parent traversal",
        );
    }
    let canonical = kodosi_os::fs::canonicalize(path);
    let canonical = canonical.map_err(|error| crate::folders::unreadable(&error))?;
    if !canonical.is_dir() {
        return invalid("Working directory is not a directory");
    }
    Ok(canonical)
}

pub(super) fn conversation_id(value: &str) -> Result<String> {
    let written = |id: uuid::Uuid| {
        let mut buffer = uuid::Uuid::encode_buffer();
        !id.is_nil() && id.hyphenated().encode_lower(&mut buffer) == value
    };
    if !uuid::Uuid::parse_str(value).is_ok_and(written) {
        return invalid("Conversation ID must be a canonical nonzero UUID");
    }
    Ok(value.to_owned())
}

fn provider_home(provider: Provider) -> Result<(&'static str, &'static str)> {
    let home = provider.agent().known().home;
    home.map_or_else(|| invalid("This agent keeps no conversations"), Ok)
}

pub(super) fn provider_root(home: &Path, provider: Provider) -> Result<PathBuf> {
    let (_, variable) = provider_home(provider)?;
    resolve_provider_root(home, provider, std::env::var_os(variable).as_deref())
}

pub(super) fn resolve_provider_root(
    home: &Path,
    provider: Provider,
    configured: Option<&std::ffi::OsStr>,
) -> Result<PathBuf> {
    let (folder, _) = provider_home(provider)?;
    let root = configured
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(folder), PathBuf::from);
    let fits = |value: &str| value.len() <= 4096 && !value.chars().any(char::is_control);
    if !root.is_absolute()
        || !root.to_str().is_some_and(fits)
        || root.components().any(|part| part == Component::ParentDir)
    {
        return invalid("Provider root must be a bounded absolute path without parent traversal");
    }
    Ok(root)
}

/// What a folder holds, as far as Kodosi looks.
pub(super) fn listed(folder: &Path) -> impl Iterator<Item = DirEntry> + use<> {
    let entries = std::fs::read_dir(folder).into_iter().flatten();
    entries.take(MAX_DIRECTORY_ENTRIES).flatten()
}

pub(super) fn open_directory(root: &Path, name: &str) -> Result<File> {
    let root = kodosi_os::fs::open_dir(root)?;
    Ok(kodosi_os::fs::open_dir_beneath(&root, name)?)
}

pub(super) fn open_file(directory: &File, name: &str) -> Result<File> {
    Ok(kodosi_os::fs::open_file_beneath(directory, name)?)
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

pub(super) fn bounded(label: &str, value: usize, maximum: usize) -> Result<usize> {
    if value == 0 || value > maximum {
        return invalid(format!("{label} must be between 1 and {maximum}"));
    }
    Ok(value)
}

pub(super) fn timestamp(value: SystemTime) -> Option<String> {
    time::UtcDateTime::from(value)
        .format(&time::format_description::well_known::Rfc3339)
        .ok()
}
