use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde_json::json;
use tokio::time::Instant;
use uuid::Uuid;

use super::{Runtime, completion::Completion};
use crate::{
    Command, Error, Result,
    chat::{ChatRequest, PicturePart},
    protocol::parse_id,
    terminal::{MOST_FILE_BYTES, PictureFormat},
};

const FOLDER: &str = "chat-pictures";
const MOST_KEPT_BYTES: u64 = 256 * 1024 * 1024;
const MOST_COMING: usize = 6;
const PATIENCE: Duration = Duration::from_secs(30);
const SMALL: &str = "small-";

#[derive(PartialEq, Eq)]
struct Wanted {
    pipe: Uuid,
    name: String,
    small: bool,
}

pub(super) struct Coming {
    folder: PathBuf,
    // Keep insertion order, including requests whose pipe is still opening.
    pictures: Vec<Fetch>,
}

impl Coming {
    pub(super) fn new(data_root: &Path) -> Self {
        Self {
            folder: folder(data_root),
            pictures: Vec::new(),
        }
    }

    fn enqueue(&mut self, wanted: Wanted, command: &Command) -> Result<()> {
        if self
            .pictures
            .iter()
            .map(|fetch| fetch.waiting.len())
            .sum::<usize>()
            >= super::events::MAX_ANSWERS
        {
            return Err(Error::Busy);
        }
        if let Some(fetch) = self.pictures.iter_mut().find(|f| f.wanted == wanted) {
            fetch.waiting.push(command.clone());
        } else {
            self.pictures.push(Fetch {
                wanted,
                waiting: vec![command.clone()],
                stage: Stage::Queued,
                until: Instant::now() + PATIENCE,
            });
        }
        Ok(())
    }
}

struct Fetch {
    wanted: Wanted,
    waiting: Vec<Command>,
    stage: Stage,
    until: Instant,
}

enum Stage {
    Queued,
    Reading { attempt: Uuid, bytes: Vec<u8> },
    Saving(Uuid),
}

impl Runtime {
    pub(super) fn fetch_picture(&mut self, command: &Command) -> Result<()> {
        let Command::ChatPicture {
            pipe, name, small, ..
        } = command
        else {
            return Err(Error::Invalid("expected a picture of a chat".to_owned()));
        };
        let pipe = parse_id(pipe)?;
        if !self.is_chat(pipe) {
            return Err(Error::NotFound);
        }
        if let Some(file) = kept(&self.coming.folder, name, *small) {
            self.picture_answered(command, &Ok(file));
            return Ok(());
        }
        self.coming.enqueue(
            Wanted {
                pipe,
                name: name.clone(),
                small: *small,
            },
            command,
        )?;
        self.ask_for_pictures();
        Ok(())
    }

    fn ask_for_pictures(&mut self) {
        let mut active = self
            .coming
            .pictures
            .iter()
            .filter(|f| !matches!(f.stage, Stage::Queued))
            .count();
        for index in 0..self.coming.pictures.len() {
            if active >= MOST_COMING {
                break;
            }
            let fetch = &self.coming.pictures[index];
            if matches!(fetch.stage, Stage::Queued)
                && let Some(attempt) = self.ask_for_part(&fetch.wanted, 0)
            {
                let fetch = &mut self.coming.pictures[index];
                fetch.stage = Stage::Reading {
                    attempt,
                    bytes: Vec::new(),
                };
                fetch.until = Instant::now() + PATIENCE;
                active += 1;
            }
        }
    }

    fn ask_for_part(&self, wanted: &Wanted, offset: u64) -> Option<Uuid> {
        let request = ChatRequest::Picture {
            name: wanted.name.clone(),
            small: wanted.small,
            offset,
        };
        self.tell_chat(wanted.pipe, serde_json::to_vec(&request).ok()?)
    }

    pub(super) fn picture_arrived(&mut self, pipe: Uuid, attempt: Option<Uuid>, part: PicturePart) {
        let wanted = Wanted {
            pipe,
            name: part.name,
            small: part.small,
        };
        let Some(index) = self.coming.pictures.iter().position(|f| f.wanted == wanted) else {
            return;
        };
        let fetch = &mut self.coming.pictures[index];
        let Stage::Reading {
            attempt: current,
            bytes,
        } = &mut fetch.stage
        else {
            return;
        };
        if Some(*current) != attempt || part.offset != bytes.len() as u64 {
            return;
        }
        if part.total == 0
            || part.total > MOST_FILE_BYTES as u64
            || (part.data.is_empty() && part.offset != part.total)
            || crate::canvas::append_part(&part.data, bytes, part.total as usize).is_err()
        {
            self.finish_picture(index, Err(gone()));
            return;
        }
        fetch.until = Instant::now() + PATIENCE;
        let have = bytes.len() as u64;
        if have < part.total {
            if self.ask_for_part(&wanted, have) != attempt {
                self.finish_picture(index, Err(gone()));
            }
            return;
        }
        // Keep this slot through the disk write so concurrent viewers share its result.
        let ticket = Uuid::now_v7();
        let bytes = std::mem::take(bytes);
        fetch.stage = Stage::Saving(ticket);
        let folder = self.coming.folder.clone();
        self.spawn(async move {
            let file = tokio::task::spawn_blocking(move || {
                keep(&folder, &wanted.name, wanted.small, &bytes)
            })
            .await
            .unwrap_or_else(|error| {
                Err(Error::Other(format!("The picture was not kept: {error}")))
            });
            Completion::ChatPicture { ticket, file }
        });
    }

    pub(super) fn picture_saved(&mut self, ticket: Uuid, file: Result<PathBuf>) {
        if let Some(index) = self
            .coming
            .pictures
            .iter()
            .position(|f| matches!(f.stage, Stage::Saving(id) if id == ticket))
        {
            self.finish_picture(index, file);
        }
    }

    fn finish_picture(&mut self, index: usize, file: Result<PathBuf>) {
        for command in self.coming.pictures.remove(index).waiting {
            self.picture_answered(&command, &file);
        }
        self.ask_for_pictures();
    }

    fn picture_answered(&self, command: &Command, file: &Result<PathBuf>) {
        match file {
            Ok(file) => {
                let mut value = super::events::answer(command, Ok(()));
                value["file"] = json!(file);
                self.emit(value);
            }
            Err(error) => self.error(command, error),
        }
    }

    pub(super) fn expire_pictures(&mut self) {
        let now = Instant::now();
        for index in (0..self.coming.pictures.len()).rev() {
            let fetch = &self.coming.pictures[index];
            let pipe = fetch.wanted.pipe;
            if fetch.until <= now
                || !self.is_chat(pipe)
                || matches!(fetch.stage, Stage::Reading { attempt, .. } if !self.carries(pipe, attempt))
            {
                for command in self.coming.pictures.remove(index).waiting {
                    self.picture_answered(&command, &Err(gone()));
                }
            }
        }
        self.ask_for_pictures();
    }
}

fn gone() -> Error {
    Error::Text(text!("This picture is no longer available."))
}

fn folder(data_root: &Path) -> PathBuf {
    data_root.join(FOLDER)
}

pub(super) async fn forget_all(data_root: &Path) {
    let folder = folder(data_root);
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await);
}

fn file_name(name: &str, small: bool, format: PictureFormat) -> Option<String> {
    let stem = name.rsplit_once('.')?.0;
    Some(format!(
        "{}{stem}.{}",
        if small { SMALL } else { "" },
        format.extension()
    ))
}

fn kept(folder: &Path, name: &str, small: bool) -> Option<PathBuf> {
    [
        PictureFormat::Jpeg,
        PictureFormat::Png,
        PictureFormat::Gif,
        PictureFormat::Webp,
    ]
    .into_iter()
    .filter_map(|format| file_name(name, small, format))
    .map(|file| folder.join(file))
    .find(|file| crate::terminal::mark_used(file))
}

fn keep(folder: &Path, name: &str, small: bool, bytes: &[u8]) -> Result<PathBuf> {
    let format = PictureFormat::of(bytes).ok_or_else(gone)?;
    if !small && !names(name, bytes) {
        return Err(gone());
    }
    let file = folder.join(file_name(name, small, format).ok_or_else(gone)?);
    kodosi_os::fs::create_private_dir(folder)?;
    kodosi_os::fs::write_private(&file, bytes)?;
    crate::terminal::keep_within(&[folder.to_path_buf()], MOST_KEPT_BYTES, &file);
    Ok(file)
}

fn names(name: &str, bytes: &[u8]) -> bool {
    let digest = crate::hex::sha256_hex(bytes);
    name.strip_prefix("picture-")
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(hash, _)| digest.starts_with(hash))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIXEL: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0bIDATx\x9cc`\0\x02\0\0\x05\0\x01z^\xab?\0\0\0\0IEND\xaeB`\x82";

    #[test]
    fn a_device_keeps_a_whole_picture_only_with_the_content_that_its_name_tells() {
        let folder = tempfile::tempdir().expect("a folder");
        let folder = kodosi_os::fs::canonicalize(folder.path()).expect("its path");
        let name = format!("picture-{}.png", &crate::hex::sha256_hex(PIXEL)[..16]);
        let file = keep(&folder, &name, false, PIXEL).expect("kept");
        assert_eq!(kept(&folder, &name, false), Some(file));
        assert_eq!(
            kept(&folder, &name, true),
            None,
            "the small copy is its own file"
        );
        assert!(keep(&folder, "picture-0a1b2c3d4e5f6a7b.png", false, PIXEL).is_err());
        assert!(keep(&folder, &name, true, b"not a picture").is_err());
    }
}
