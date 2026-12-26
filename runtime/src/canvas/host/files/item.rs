//! One file on a canvas: what is known of it, its copy, and how it is read.

use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
    time::SystemTime,
};

use bytes::Bytes;
use tokio::io::AsyncReadExt as _;

use super::{super::page, Stamp};
use crate::{
    canvas::{CanvasItem, CanvasKind, DocumentView, MOST_FILE_BYTES, MOST_KEY, kind_of},
    files::{TEXT_START, is_text},
    text::Text,
};

pub(crate) const MOST_PAGE_SOURCE: u64 = 8 * 1024 * 1024;
const NAME_CHARACTERS: usize = 128;

static FORMATS: LazyLock<documents::Formats> = LazyLock::new(documents_cli::formats);
static TEMP: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = std::env::temp_dir();
    kodosi_os::fs::canonicalize(&folder).unwrap_or(folder)
});

/// What the last look at a file found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    bytes: u64,
    modified: Option<SystemTime>,
    /// The file is gone, so this is its copy.
    recovered: bool,
}

impl From<std::fs::Metadata> for Seen {
    fn from(metadata: std::fs::Metadata) -> Self {
        Self {
            bytes: metadata.len(),
            modified: metadata.modified().ok(),
            recovered: false,
        }
    }
}

/// What came of another look at a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Same,
    /// It is there for the first time, or gone.
    New,
    Changed,
}

pub(super) struct Item {
    path: PathBuf,
    /// Where a page from a folder for temporary files is kept. The computer empties that folder.
    pub(super) copy: Option<PathBuf>,
    saved_digest: Option<String>,
    pub(super) listed: CanvasItem,
    seen: Option<Seen>,
    digest: Option<String>,
}

impl Item {
    pub(super) async fn new(pages: &Path, path: PathBuf, kind: CanvasKind, at: u64) -> Self {
        let key = key_of(&path);
        let copy = if is_html(&path) {
            let copy = pages
                .join(crate::hex::sha256_hex(key.as_bytes()))
                .with_extension("html");
            let temporary = path.starts_with(&*TEMP)
                || cfg!(unix) && path.starts_with("/tmp")
                || cfg!(target_os = "macos") && path.starts_with("/private/tmp");
            (temporary || tokio::fs::try_exists(&copy).await.unwrap_or(false)).then_some(copy)
        } else {
            None
        };
        Self {
            listed: CanvasItem {
                key,
                recovered_path: None,
                name: name_of(&path),
                kind,
                has_preview: written_as_page(&path, kind),
                view: None,
                revision: at,
                bytes: 0,
                changed: at,
                missing: false,
            },
            path,
            copy,
            saved_digest: None,
            seen: None,
            digest: None,
        }
    }

    fn recovered(&self) -> bool {
        self.seen.as_ref().is_some_and(|seen| seen.recovered)
    }

    pub(super) fn source(&self) -> &Path {
        self.copy
            .as_deref()
            .filter(|_| self.recovered())
            .unwrap_or(&self.path)
    }

    /// Whether this is the file at `path`, or its copy lies there.
    pub(super) fn is_at(&self, path: &Path) -> bool {
        self.listed.key == key_of(path) || self.source() == path
    }

    /// Shows the file again, because somebody named it or its copy.
    pub(super) async fn show(&mut self, named: Examined, at: u64) {
        let seen = Seen {
            recovered: self.path != named.path,
            ..named.seen
        };
        if self.changed(&seen) {
            self.revise(at);
        }
        self.listed.changed = at;
        self.update(seen, named.view).await;
    }

    /// Looks whether the file is still there and still the same.
    pub(super) async fn look(&mut self, stamp: &mut Stamp) -> Look {
        let Some(seen) = self.inspect().await else {
            if self.listed.missing {
                return Look::Same;
            }
            self.listed.missing = true;
            self.listed.changed = if self.seen.is_some() { stamp.next() } else { 0 };
            return Look::New;
        };
        if !self.changed(&seen) {
            return Look::Same;
        }
        let known = self.seen.is_some() || self.listed.missing;
        if known {
            self.revise(stamp.next());
        }
        let view = view_of(&self.path, seen.bytes).await;
        self.update(seen, view).await;
        if known { Look::Changed } else { Look::New }
    }

    async fn update(&mut self, seen: Seen, view: Option<DocumentView>) {
        self.listed.view = view;
        self.listed.bytes = seen.bytes;
        self.listed.missing = false;
        self.seen = Some(seen);
        self.listed.recovered_path = self.recovered().then(|| key_of(self.source()));
        if self.copy.is_some()
            && !self.recovered()
            && let Ok(loaded) = self.load().await
        {
            self.digest.get_or_insert(loaded.digest);
        }
    }

    async fn inspect(&self) -> Option<Seen> {
        match tokio::fs::metadata(&self.path).await {
            Ok(metadata) => metadata.is_file().then(|| metadata.into()),
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound
                    && (self.seen.is_none() || self.recovered()) =>
            {
                let metadata = tokio::fs::symlink_metadata(self.copy.as_ref()?)
                    .await
                    .ok()?;
                (metadata.is_file() && metadata.len() <= MOST_FILE_BYTES).then(|| Seen {
                    recovered: true,
                    ..metadata.into()
                })
            }
            Err(_) => None,
        }
    }

    async fn save(path: PathBuf, bytes: Bytes) -> bool {
        let saved = tokio::task::spawn_blocking(move || {
            let existing = std::fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_file() && meta.len() <= MOST_FILE_BYTES);
            if existing
                && let Some(previous) = kodosi_os::fs::read_private(&path)?
                && previous.as_slice() == bytes.as_ref()
            {
                return Ok(());
            }
            kodosi_os::fs::write_private(&path, &bytes).inspect_err(|_| {
                if existing {
                    drop(std::fs::remove_file(path));
                }
            })
        })
        .await
        .map_err(std::io::Error::other)
        .flatten();
        if let Err(error) = saved {
            tracing::warn!(%error, "could not keep a temporary canvas page");
            return false;
        }
        true
    }

    /// The file as it is now. It can have changed since the last look.
    pub(super) async fn read(&mut self, stamp: &mut Stamp) -> Result<Bytes, Text> {
        let loaded = self.load().await?;
        if (self.digest.as_ref()).is_some_and(|before| *before != loaded.digest) {
            self.revise(stamp.next());
            self.listed.bytes = loaded.seen.bytes;
            self.listed.view = loaded.view;
            self.seen = Some(loaded.seen);
        }
        self.digest = Some(loaded.digest);
        Ok(loaded.bytes)
    }

    async fn load(&mut self) -> Result<Loaded, Text> {
        let most = most_of(self.listed.has_preview);
        let mut loaded = load(self.source().to_owned(), self.listed.name.clone(), most).await?;
        loaded.seen.recovered = self.recovered();
        if !loaded.seen.recovered
            && let Some(copy) = &self.copy
            && self.saved_digest.as_ref() != Some(&loaded.digest)
        {
            self.saved_digest = Self::save(copy.clone(), loaded.bytes.clone())
                .await
                .then(|| loaded.digest.clone());
        }
        Ok(loaded)
    }

    pub(super) async fn forget(&self) {
        if let Some(copy) = &self.copy {
            drop(tokio::fs::remove_file(copy).await);
        }
    }

    fn changed(&self, seen: &Seen) -> bool {
        self.listed.missing || self.seen.as_ref() != Some(seen)
    }

    fn revise(&mut self, revision: u64) {
        self.listed.revision = revision;
        self.listed.changed = revision;
        self.digest = None;
    }
}

/// A file that the canvas can show, as it was when somebody named it.
pub(in crate::canvas::host) struct Examined {
    pub(super) path: PathBuf,
    pub(super) kind: CanvasKind,
    view: Option<DocumentView>,
    seen: Seen,
    pub(in crate::canvas::host) loads: Option<String>,
}

impl Examined {
    pub(in crate::canvas::host) fn name(&self) -> String {
        name_of(&self.path)
    }

    pub(in crate::canvas::host) fn address(&self) -> Option<String> {
        reqwest::Url::from_file_path(&self.path)
            .ok()
            .map(String::from)
    }
}

/// A file of the canvas as it was read.
struct Loaded {
    bytes: Bytes,
    digest: String,
    seen: Seen,
    view: Option<DocumentView>,
}

pub(in crate::canvas::host) async fn examine_all(
    paths: Vec<PathBuf>,
) -> Result<Vec<Examined>, Text> {
    let mut checked = Vec::with_capacity(paths.len());
    for path in paths {
        checked.push(examine(path).await?);
    }
    Ok(checked)
}

async fn examine(path: PathBuf) -> Result<Examined, Text> {
    let name = path.display().to_string();
    let metadata = tokio::fs::metadata(&path)
        .await
        .map_err(|_| no_file(&name))?;
    if !metadata.is_file() {
        return Err(text!("{name} is not a file.", name = name));
    }
    let kind = match kind_of(&path) {
        Some(kind) => kind,
        None if starts_as_text(&path).await => CanvasKind::Page,
        None => return Err(cannot_show(&name)),
    };
    let most = most_of(written_as_page(&path, kind));
    if metadata.len() > most {
        return Err(text!(
            "{name} has {size} MB. The canvas takes files up to {most} MB.",
            name = name,
            size = metadata.len().div_ceil(1024 * 1024),
            most = most / 1024 / 1024
        ));
    }
    let path = kodosi_os::fs::canonicalize(&path).unwrap_or(path);
    if key_of(&path).len() > MOST_KEY {
        return Err(Text::plain(format!(
            "The path of {name} is too long for the canvas."
        )));
    }
    let loads = if is_html(&path) {
        tokio::fs::read(&path)
            .await
            .ok()
            .and_then(|source| page::network_reference(&source))
    } else {
        None
    };
    Ok(Examined {
        view: view_of(&path, metadata.len()).await,
        path,
        kind,
        seen: metadata.into(),
        loads,
    })
}

async fn view_of(path: &Path, bytes: u64) -> Option<DocumentView> {
    let view = crate::canvas::view_of(path)?;
    if view != DocumentView::Text {
        return Some(view);
    }
    if bytes > MOST_PAGE_SOURCE {
        return None;
    }
    view_in(path, &tokio::fs::read(path).await.ok()?)
}

/// What the documents show of this file. Not every text is one of theirs.
fn view_in(path: &Path, source: &[u8]) -> Option<DocumentView> {
    crate::canvas::view_of(path).filter(|view| {
        *view != DocumentView::Text
            || source.len() as u64 <= MOST_PAGE_SOURCE && FORMATS.opens(path, source)
    })
}

async fn load(path: PathBuf, name: String, most: u64) -> Result<Loaded, Text> {
    tokio::task::spawn_blocking(move || {
        let unreadable = |_| crate::files::unreadable(&name);
        let file = std::fs::File::open(&path).map_err(unreadable)?;
        let seen = file.metadata().map_err(unreadable)?;
        let mut source = Vec::new();
        std::io::Read::read_to_end(&mut std::io::Read::take(file, most + 1), &mut source)
            .map_err(unreadable)?;
        if source.len() as u64 > most {
            return Err(text!(
                "{name} grew past {most} MB.",
                name = &name,
                most = most / 1024 / 1024
            ));
        }
        Ok(Loaded {
            digest: crate::hex::sha256_hex(&source),
            seen: seen.into(),
            view: view_in(&path, &source),
            bytes: source.into(),
        })
    })
    .await
    .map_err(|_| text!("The canvas could not read the file."))?
}

async fn starts_as_text(path: &Path) -> bool {
    let mut start = Vec::with_capacity(TEXT_START);
    let read = async {
        let file = tokio::fs::File::open(path).await?;
        file.take(TEXT_START as u64).read_to_end(&mut start).await
    };
    read.await.is_ok() && is_text(&start)
}

pub(in crate::canvas::host) fn no_file(name: &str) -> Text {
    text!("There is no file {name}.", name = name)
}

pub(in crate::canvas::host) fn cannot_show(name: &str) -> Text {
    text!(
        "The canvas cannot show {name}. It shows text, pages, pictures, documents, sheets, presentations and PDFs.",
        name = name
    )
}

/// The canvas writes a page for this file, and an app shows that in its place.
fn written_as_page(path: &Path, kind: CanvasKind) -> bool {
    kind == CanvasKind::Page && !is_html(path) || has_extension(path, &["svg"])
}

/// The canvas writes a page from the whole source, so that has a smaller limit.
const fn most_of(written_as_page: bool) -> u64 {
    if written_as_page {
        MOST_PAGE_SOURCE
    } else {
        MOST_FILE_BYTES
    }
}

fn is_html(path: &Path) -> bool {
    has_extension(path, &["html", "htm"])
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    let own = path.extension().and_then(|extension| extension.to_str());
    own.is_some_and(|own| {
        extensions
            .iter()
            .any(|known| own.eq_ignore_ascii_case(known))
    })
}

pub(in crate::canvas::host) fn key_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| key_of(path), |name| name.to_string_lossy().into_owned())
        .chars()
        .take(NAME_CHARACTERS)
        .collect()
}
