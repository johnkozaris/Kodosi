//! Copilot CLI has no words that make it quiet, only its settings. Kodosi changes them while one of
//! its terminals holds them, and puts back what it changed when the last one lets go.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    fs::{File, OpenOptions, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{DeserializeOwned, MapAccess, Visitor},
};
use serde_json::{Value, value::RawValue};
use tokio::task::spawn_blocking;
use uuid::Uuid;

use super::kept::lock;

const FILE: &str = "quiet-settings.json";
const SETTINGS: &str = "settings.json";
const SETTINGS_LOCK: &str = "settings.json.lock";
const MOST_BYTES: usize = 1024 * 1024;
const LOCK_WAIT: Duration = Duration::from_secs(5);
const LOCK_RETRY: Duration = Duration::from_millis(50);

fn quiet_values() -> [(&'static str, Value); 4] {
    [
        ("showReasoning", Value::Bool(false)),
        ("showTimestamps", Value::Bool(false)),
        ("showToolDurations", Value::Bool(false)),
        ("banner", Value::from("never")),
    ]
}

/// The settings of the account in this folder.
pub(super) fn settings_file(folder: &Path) -> Option<PathBuf> {
    folder.is_absolute().then(|| folder.join(SETTINGS))
}

pub(crate) struct QuietSettings {
    file: PathBuf,
    /// Who holds what changes here at once. The settings follow, one change after the other.
    records: Mutex<BTreeMap<PathBuf, Record>>,
    writing: Mutex<()>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    terminals: BTreeSet<Uuid>,
    keys: BTreeMap<String, Replaced>,
    #[serde(default)]
    created: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Replaced {
    original: Option<Value>,
    written: Value,
}

impl QuietSettings {
    pub(super) fn load(data_root: &Path) -> Arc<Self> {
        let file = data_root.join(FILE);
        let records = std::fs::read(&file).ok();
        let records = records.and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let quiet = Arc::new(Self {
            file,
            records: Mutex::new(records.unwrap_or_default()),
            writing: Mutex::new(()),
        });
        for settings in quiet.leave(everyone) {
            quiet.follow(&settings);
        }
        quiet
    }

    pub(crate) fn held_by(&self, terminal: Uuid) -> Option<PathBuf> {
        let records = lock(&self.records);
        let held = records
            .iter()
            .find(|(_, record)| record.terminals.contains(&terminal));
        held.map(|(settings, _)| settings.clone())
    }

    /// Makes the settings quiet for this terminal. Says no when it holds them already.
    pub(crate) async fn hold(self: &Arc<Self>, terminal: Uuid, settings: PathBuf) -> bool {
        let joined = {
            let mut records = lock(&self.records);
            let record = records.entry(settings.clone()).or_default();
            record.terminals.insert(terminal)
        };
        if joined {
            let quiet = Arc::clone(self);
            drop(spawn_blocking(move || quiet.follow(&settings)).await);
        }
        joined
    }

    pub(crate) fn release(self: &Arc<Self>, terminal: Uuid) {
        drop(self.let_go(|_, terminals| terminals.remove(&terminal)));
    }

    pub(crate) fn release_hold(self: &Arc<Self>, terminal: Uuid, settings: &Path) {
        drop(self.let_go(|held, terminals| held == settings && terminals.remove(&terminal)));
    }

    pub(crate) async fn release_all(self: &Arc<Self>) {
        self.let_go(everyone).await;
    }

    /// The settings follow beside the caller, who may wait for it.
    fn let_go<F: Fn(&Path, &mut BTreeSet<Uuid>) -> bool>(
        self: &Arc<Self>,
        leaves: F,
    ) -> impl Future<Output = ()> + use<F> {
        let free = self.leave(leaves);
        let following = (!free.is_empty()).then(|| {
            let quiet = Arc::clone(self);
            spawn_blocking(move || free.iter().for_each(|settings| quiet.follow(settings)))
        });
        async move {
            if let Some(following) = following {
                drop(following.await);
            }
        }
    }

    /// The settings that nobody holds after this.
    fn leave(&self, leaves: impl Fn(&Path, &mut BTreeSet<Uuid>) -> bool) -> Vec<PathBuf> {
        let mut records = lock(&self.records);
        let free = records.iter_mut().filter_map(|(settings, record)| {
            let left = leaves(settings, &mut record.terminals);
            (left && record.terminals.is_empty()).then(|| settings.clone())
        });
        free.collect()
    }

    /// Makes the settings what their record asks for now, whoever joined or left meanwhile.
    fn follow(&self, settings: &Path) {
        let _writing = lock(&self.writing);
        let Some(record) = lock(&self.records).get(settings).cloned() else {
            return;
        };
        if !record.terminals.is_empty() {
            if let Err(error) = self.apply(settings) {
                tracing::warn!(%error, settings = %settings.display(), "Copilot CLI starts without its quiet settings");
            }
            return;
        }
        if let Err(error) = restore(settings, &record) {
            tracing::warn!(%error, settings = %settings.display(), "the settings of Copilot CLI stay quiet until Kodosi starts again");
        } else {
            let mut records = lock(&self.records);
            let record = records.remove(settings).unwrap_or_default();
            if !record.terminals.is_empty() {
                let joined = Record {
                    terminals: record.terminals,
                    ..Record::default()
                };
                records.insert(settings.to_owned(), joined);
            }
        }
        if let Err(error) = self.save() {
            tracing::warn!(%error, "what Kodosi put back in the settings of Copilot CLI was not saved");
        }
    }

    /// The backup record is written before `settings.json`, so a crash mid-write stays recoverable.
    fn apply(&self, settings: &Path) -> io::Result<()> {
        let _lock = lock_settings(settings)?;
        let (mut members, created) =
            read(settings)?.map_or_else(|| (Members::default(), true), |members| (members, false));
        let mut replaced = BTreeMap::new();
        for (key, quiet) in quiet_values() {
            let current = members.get(key);
            if current.as_ref() != Some(&quiet) {
                members.set(key, &quiet)?;
                let value = Replaced {
                    original: current,
                    written: quiet,
                };
                replaced.insert(key.to_owned(), value);
            }
        }
        if replaced.is_empty() {
            return Ok(());
        }
        let bytes = encoded(&members)?;
        if bytes.len() > MOST_BYTES {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if let Some(record) = lock(&self.records).get_mut(settings) {
            record.keys.extend(replaced);
            record.created |= created;
        }
        self.save()?;
        kodosi_os::fs::replace_keeping_permissions(settings, &bytes)
    }

    fn save(&self) -> io::Result<()> {
        let bytes = serde_json::to_vec(&*lock(&self.records))?;
        kodosi_os::fs::write_private(&self.file, &bytes)
    }
}

fn everyone(_: &Path, terminals: &mut BTreeSet<Uuid>) -> bool {
    terminals.clear();
    true
}

fn restore(settings: &Path, record: &Record) -> io::Result<()> {
    if record.keys.is_empty() {
        return Ok(());
    }
    let _lock = match lock_settings(settings) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        lock => lock?,
    };
    let mut members = match read::<Members>(settings) {
        Ok(Some(members)) => members,
        Ok(None) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(()),
        Err(error) => return Err(error),
    };
    let mut changed = false;
    for (key, kept) in &record.keys {
        if members.get(key).as_ref() == Some(&kept.written) {
            match &kept.original {
                Some(original) => members.set(key, original)?,
                None => members.remove(key),
            }
            changed = true;
        }
    }
    if !changed {
        Ok(())
    } else if record.created && members.0.is_empty() {
        std::fs::remove_file(settings)
    } else {
        kodosi_os::fs::replace_keeping_permissions(settings, &encoded(&members)?)
    }
}

fn lock_settings(settings: &Path) -> io::Result<File> {
    lock_beside(settings, SETTINGS_LOCK)
}

pub(super) fn lock_beside(file: &Path, name: &str) -> io::Result<File> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file.with_file_name(name))?;
    let asked = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::WouldBlock) if asked.elapsed() < LOCK_WAIT => {
                std::thread::sleep(LOCK_RETRY);
            }
            Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::WouldBlock.into()),
            Err(TryLockError::Error(error)) => return Err(error),
        }
    }
}

pub(super) fn read<T: DeserializeOwned>(file: &Path) -> io::Result<Option<T>> {
    match std::fs::symlink_metadata(file) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(invalid("the file of Copilot CLI is not a file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut bytes = Vec::new();
    File::open(file)?
        .take(MOST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MOST_BYTES {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| invalid(error.to_string()))
}

fn encoded(members: &Members) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec_pretty(members)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Default)]
struct Members(Vec<(String, Box<RawValue>)>);

impl Members {
    fn get(&self, key: &str) -> Option<Value> {
        let (_, value) = self.0.iter().rev().find(|(name, _)| name == key)?;
        serde_json::from_str(value.get()).ok()
    }

    fn set(&mut self, key: &str, value: &Value) -> serde_json::Result<()> {
        let value = serde_json::value::to_raw_value(value)?;
        let mut found = false;
        for (_, held) in self.0.iter_mut().filter(|(name, _)| name == key) {
            held.clone_from(&value);
            found = true;
        }
        if !found {
            self.0.push((key.to_owned(), value));
        }
        Ok(())
    }

    fn remove(&mut self, key: &str) {
        self.0.retain(|(name, _)| name != key);
    }
}

impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Object;

        impl<'de> Visitor<'de> for Object {
            type Value = Members;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Members, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(Members(members))
            }
        }

        deserializer.deserialize_map(Object)
    }
}

impl Serialize for Members {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, value)| (key, value)))
    }
}

#[cfg(test)]
#[path = "quiet_tests.rs"]
mod tests;
