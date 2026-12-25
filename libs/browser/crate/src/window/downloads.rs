use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde_json::json;
use stream::pipe::Step;

use super::Live;
use crate::{Error, message::Download};

const MOST_DOWNLOADS: usize = 16;

/// The downloads on their way, each with its place among those that the viewers see.
pub(super) struct Downloads {
    running: HashMap<String, usize>,
    allowed: bool,
}

impl Downloads {
    /// The page that a window opens with may be a file.
    pub(super) fn new() -> Self {
        Self {
            running: HashMap::new(),
            allowed: true,
        }
    }

    /// Somebody did something in the window that may start one download.
    pub(super) const fn allow(&mut self) {
        self.allowed = true;
    }
}

impl Live {
    pub(crate) fn download_began(&mut self, guid: String, name: String) {
        let allowed = std::mem::take(&mut self.downloads.allowed);
        if !allowed || self.downloads.running.len() >= MOST_DOWNLOADS {
            self.engine
                .devtools
                .send("Browser.cancelDownload", &json!({ "guid": guid }), None);
            return;
        }
        if self.state.downloads.len() == MOST_DOWNLOADS
            && let Some(index) = self.state.downloads.iter().position(|entry| entry.done)
        {
            self.remove_download(index);
        }
        let place = self.state.downloads.len();
        self.downloads.running.insert(guid.clone(), place);
        self.state.downloads.push(Download {
            id: guid,
            name,
            path: String::new(),
            done: false,
        });
        self.dirty = true;
    }

    pub(crate) fn download_ended(&mut self, guid: String, done: bool) {
        let source = self.engine.download_path(&guid);
        let Some(&index) = self.downloads.running.get(&guid).filter(|_| done) else {
            self.delivered(&guid, None);
            tokio::spawn(async move { drop(tokio::fs::remove_file(source).await) });
            return;
        };
        let name = self.state.downloads[index].name.clone();
        let folder = self.folder.clone();
        self.work.spawn(async move {
            let path = match deliver(&source, &folder, &name).await {
                Ok(path) => Some(path),
                Err(problem) => {
                    tracing::warn!(%problem, "the download stays out of the folder");
                    drop(tokio::fs::remove_file(source).await);
                    None
                }
            };
            Box::new(move |live: &mut Self| live.delivered(&guid, path)) as Step<Self>
        });
    }

    pub(super) fn delivered(&mut self, guid: &str, path: Option<PathBuf>) {
        let Some(index) = self.downloads.running.remove(guid) else {
            return;
        };
        if let Some(path) = path {
            let entry = &mut self.state.downloads[index];
            entry.path = path.display().to_string();
            entry.done = true;
        } else {
            self.remove_download(index);
        }
        self.dirty = true;
    }

    fn remove_download(&mut self, index: usize) {
        self.state.downloads.remove(index);
        for position in self.downloads.running.values_mut() {
            if *position > index {
                *position -= 1;
            }
        }
    }
}

pub(super) async fn deliver(source: &Path, folder: &Path, name: &str) -> Result<PathBuf, Error> {
    use tokio::io::AsyncWriteExt as _;

    let name = Path::new(name)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("download");
    tokio::fs::create_dir_all(folder).await?;
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let extension = path.extension().and_then(|extension| extension.to_str());
    for number in 1u32.. {
        let target = if number == 1 {
            folder.join(name)
        } else {
            folder.join(extension.map_or_else(
                || format!("{stem} {number}"),
                |extension| format!("{stem} {number}.{extension}"),
            ))
        };
        // Reserve the name atomically, even when another window finishes at the same time.
        match tokio::fs::hard_link(source, &target).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => {
                let mut input = tokio::fs::File::open(source).await?;
                let mut output = match tokio::fs::File::create_new(&target).await {
                    Ok(file) => file,
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(error.into()),
                };
                let copied = async {
                    tokio::io::copy(&mut input, &mut output).await?;
                    output.flush().await
                }
                .await;
                if let Err(error) = copied {
                    drop(output);
                    drop(tokio::fs::remove_file(&target).await);
                    return Err(error.into());
                }
            }
        }
        drop(tokio::fs::remove_file(source).await);
        return Ok(target);
    }
    Err(Error::Io(std::io::ErrorKind::AlreadyExists.into()))
}
