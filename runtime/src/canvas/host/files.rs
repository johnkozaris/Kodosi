//! The files on a canvas: which ones, whether they are still there, and what is new in them.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use bytes::Bytes;

use super::page;
use crate::{
    canvas::{CanvasAnswer, CanvasItem, CanvasKind, MOST_ITEMS, kind_of},
    pipe::{BROWSER_PIPE, PART_BYTES},
    text::Text,
};

mod item;
pub(crate) use item::MOST_PAGE_SOURCE;
pub(super) use item::{Examined, cannot_show, examine_all, key_of, no_file};
use item::{Item, Look};

const SNAPSHOT_KEPT: std::time::Duration = std::time::Duration::from_mins(1);

/// Counts the changes of a canvas, so that people see what is new to them.
#[derive(Default)]
pub(super) struct Stamp(u64);

impl Stamp {
    pub(super) const fn next(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    pub(super) const fn now(&self) -> u64 {
        self.0
    }
}

pub(super) struct Checked {
    pub(super) any: bool,
    pub(super) changed: Vec<String>,
}

struct Snapshot {
    key: String,
    revision: u64,
    source: Bytes,
    preview: Option<Bytes>,
    used: tokio::time::Instant,
}

impl Snapshot {
    async fn preview(&mut self, item: &CanvasItem) -> Result<&Bytes, Text> {
        if let Some(ref bytes) = self.preview {
            return Ok(bytes);
        }
        let (source, name, written) = (self.source.clone(), item.name.clone(), item.has_preview);
        let making = move || {
            if written {
                return Ok(page::page(&name, &source).into());
            }
            crate::files::copy_within(&source, notes::MOST_FILE_BYTES)
        };
        let made = tokio::task::spawn_blocking(making).await;
        let made = made.map_err(|_| text!("The canvas could not read the file."))?;
        Ok(self
            .preview
            .insert(made.map_err(|error| error.text())?.into()))
    }
}

pub(super) struct Shown {
    pub key: String,
    pub name: String,
    pub loads: Option<String>,
}

pub(super) struct Showing {
    pub shown: Vec<Shown>,
    pub dropped: Vec<String>,
}

pub(super) struct Files {
    pages: PathBuf,
    items: Vec<Item>,
    snapshot: Option<Snapshot>,
    pub(super) stamp: Stamp,
}

impl Files {
    pub(super) fn new(folder: &Path) -> Self {
        Self {
            pages: folder.to_owned(),
            items: Vec::new(),
            snapshot: None,
            stamp: Stamp::default(),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(super) fn contains(&self, key: &str) -> bool {
        self.items.iter().any(|item| item.listed.key == key)
    }

    pub(super) fn items(&self) -> Vec<CanvasItem> {
        self.items.iter().map(|item| item.listed.clone()).collect()
    }

    pub(super) fn file(&self, key: &str) -> Option<(PathBuf, String)> {
        let item = self.items.iter().find(|item| item.listed.key == key)?;
        Some((item.source().to_owned(), item.listed.name.clone()))
    }

    pub(super) fn saved(&self) -> (Vec<String>, Option<usize>) {
        let paths = self
            .items
            .iter()
            .map(|item| item.listed.key.clone())
            .collect();
        let preferred = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.listed.missing)
            .max_by_key(|(_, item)| item.listed.changed)
            .map(|(index, _)| index);
        (paths, preferred)
    }

    pub(super) async fn show(&mut self, files: Vec<Examined>) -> Showing {
        let mut shown = Vec::new();
        for file in files {
            let (at, loads) = (self.stamp.next(), file.loads.clone());
            let known = self.items.iter().position(|item| item.is_at(&file.path));
            let mut item = match known {
                Some(place) => self.items.remove(place),
                None => Item::new(&self.pages, file.path.clone(), file.kind, at).await,
            };
            item.show(file, at).await;
            shown.push(Shown {
                key: item.listed.key.clone(),
                name: item.listed.name.clone(),
                loads,
            });
            self.items.insert(0, item);
        }
        let mut dropped = Vec::new();
        for item in self.items.drain(MOST_ITEMS.min(self.items.len())..) {
            item.forget().await;
            dropped.push(item.listed.name);
        }
        if let [first, _, ..] = shown.as_slice()
            && let Some(item) = self
                .items
                .iter_mut()
                .find(|item| item.listed.key == first.key)
        {
            item.listed.changed = self.stamp.next();
        }
        self.forget_unlisted_snapshot();
        Showing { shown, dropped }
    }

    pub(super) async fn restore(&mut self, paths: Vec<String>, preferred: Option<usize>) {
        for key in paths.into_iter().take(MOST_ITEMS).rev() {
            let path = PathBuf::from(&key);
            // The canvas showed it before. What its ending does not say was text.
            let kind = kind_of(&path).unwrap_or(CanvasKind::Page);
            if !self.contains(&key) {
                let item = Item::new(&self.pages, path, kind, self.stamp.next()).await;
                self.items.insert(0, item);
            }
        }
        self.check().await;
        self.prune().await;
        if let Some(index) = preferred
            && let Some(item) = self.items.get_mut(index)
            && !item.listed.missing
        {
            item.listed.changed = self.stamp.next();
        }
    }

    async fn prune(&self) {
        let Ok(mut entries) = tokio::fs::read_dir(&self.pages).await else {
            return;
        };
        while let Ok(Some(entry)) = entries.next_entry().await {
            let path = entry.path();
            if path
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| name.strip_suffix(".html"))
                .and_then(crate::hex::hash_from_hex)
                .is_some()
                && !self
                    .items
                    .iter()
                    .any(|item| item.copy.as_ref() == Some(&path))
            {
                drop(tokio::fs::remove_file(path).await);
            }
        }
    }

    pub(super) async fn check(&mut self) -> Checked {
        let mut any = false;
        let mut changed = Vec::new();
        let Self { items, stamp, .. } = self;
        for item in items {
            let look = item.look(stamp).await;
            any |= look != Look::Same;
            if look == Look::Changed {
                changed.push(item.listed.key.clone());
            }
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.used.elapsed() > SNAPSHOT_KEPT)
        {
            self.snapshot = None;
        }
        Checked { any, changed }
    }

    pub(super) async fn remove(&mut self, keys: &[String]) {
        for item in self.items.extract_if(.., |item| {
            keys.is_empty() || keys.contains(&item.listed.key)
        }) {
            item.forget().await;
        }
        self.forget_unlisted_snapshot();
    }

    fn forget_unlisted_snapshot(&mut self) {
        self.snapshot = self
            .snapshot
            .take()
            .filter(|snapshot| snapshot.key == BROWSER_PIPE || self.contains(&snapshot.key));
    }

    pub(super) async fn read(
        &mut self,
        key: &str,
        revision: u64,
        offset: u64,
        preview: bool,
    ) -> Result<CanvasAnswer, Text> {
        let item = self
            .items
            .iter_mut()
            .find(|item| item.listed.key == key)
            .ok_or_else(|| text!("This item is no longer on the canvas."))?;
        if item.listed.missing {
            return Err(text!(
                "{name} is missing. The agent can show it again.",
                name = &item.listed.name
            ));
        }
        let fresh = self
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.key == key && snapshot.revision == revision);
        if item.listed.revision == revision && !fresh {
            let source = item.read(&mut self.stamp).await?;
            self.snapshot = Some(Snapshot {
                key: key.to_owned(),
                revision: item.listed.revision,
                source,
                preview: None,
                used: tokio::time::Instant::now(),
            });
        }
        if item.listed.revision != revision {
            return Ok(CanvasAnswer::Stale {
                revision: item.listed.revision,
            });
        }
        let snapshot = self
            .snapshot
            .as_mut()
            .ok_or_else(|| text!("The canvas could not read the file."))?;
        snapshot.used = tokio::time::Instant::now();
        let has_preview = item.listed.has_preview || item.listed.kind == CanvasKind::Picture;
        let bytes = if preview && has_preview {
            snapshot.preview(&item.listed).await?
        } else {
            &snapshot.source
        };
        part(bytes, offset)
    }

    /// A part of what the browser shows. The picture comes with the first part, and stays for the others.
    pub(super) fn read_browser(
        &mut self,
        revision: u64,
        offset: u64,
        picture: Option<Bytes>,
    ) -> Result<CanvasAnswer, Text> {
        if let Some(source) = picture {
            self.snapshot = Some(Snapshot {
                key: BROWSER_PIPE.to_owned(),
                revision,
                source,
                preview: None,
                used: tokio::time::Instant::now(),
            });
        }
        let snapshot = self.snapshot.as_ref();
        let snapshot = snapshot
            .filter(|snapshot| snapshot.key == BROWSER_PIPE && snapshot.revision == revision)
            .ok_or_else(|| text!("The browser is busy. Try again."))?;
        part(&snapshot.source, offset)
    }
}

fn part(bytes: &Bytes, offset: u64) -> Result<CanvasAnswer, Text> {
    let total = bytes.len();
    let start = usize::try_from(offset).map_err(|_| Text::plain("This part is past the end."))?;
    if start > total || (start == total && total > 0) {
        return Err(Text::plain("This part is past the end."));
    }
    let end = (start + PART_BYTES).min(total);
    Ok(CanvasAnswer::Part {
        total: total as u64,
        data: crate::pipe::BASE64.encode(&bytes[start..end]),
    })
}
