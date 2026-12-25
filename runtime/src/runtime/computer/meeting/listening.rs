//! The file that a meeting is written into while people speak.

use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

use same_file::Handle;
use time::{OffsetDateTime, UtcOffset};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::transcript::{Line, Transcript, Voice};
use crate::{
    protocol::Meeting,
    speech::{ListenSide, ListenWord},
    text::language,
};

const FOLDER: &str = "calls";
const MOST_BYTES: u64 = crate::canvas::MOST_PAGE_SOURCE;
const LONGEST: i64 = 4 * 60 * 60 * 1000;

pub(crate) enum Ended {
    Empty(PathBuf),
    Transcript { name: String, notes: bool },
}

/// A meeting that this computer writes down in a file.
pub(crate) struct Listening {
    call: Uuid,
    source: String,
    since: i64,
    offset: UtcOffset,
    path: PathBuf,
    file: Handle,
    header: String,
    name: String,
    transcript: Transcript,
    bytes: u64,
    pending: Vec<u8>,
    full: bool,
    notes: bool,
    app: CancellationToken,
}

impl Listening {
    pub(crate) fn start(
        folder: &Path,
        source: &str,
        now: i64,
        offset_minutes: i16,
        notes: bool,
        room: bool,
        app: CancellationToken,
    ) -> io::Result<Self> {
        let offset =
            UtcOffset::from_whole_seconds(i32::from(offset_minutes) * 60).unwrap_or(UtcOffset::UTC);
        let at = moment(now, offset);
        let day = format!(
            "{:04}-{:02}-{:02}",
            at.year(),
            u8::from(at.month()),
            at.day()
        );
        let title = |time: &str| {
            let (day, time) = (day.clone(), time.to_owned());
            if room {
                text!("Meeting {day} {time}", day = day, time = time)
            } else {
                text!("Call {day} {time}", day = day, time = time)
            }
            .in_language(language())
        };
        let hour = format!("{:02}.{:02}", at.hour(), at.minute());
        let clock = format!("{:02}:{:02}", at.hour(), at.minute());
        let head = format!("# {}\n\n", title(&clock));
        let calls = folder.join(FOLDER);
        let (name, file) = create(&calls, &title(&hour), head.as_bytes())?;
        Ok(Self {
            call: Uuid::now_v7(),
            source: source.to_owned(),
            since: now,
            offset,
            path: kodosi_os::fs::canonicalize(&calls)
                .unwrap_or(calls)
                .join(&name),
            file: Handle::from_file(file)?,
            name: format!("{FOLDER}/{name}"),
            transcript: if room {
                Transcript::of_a_room()
            } else {
                Transcript::default()
            },
            bytes: head.len() as u64,
            header: head,
            pending: Vec::new(),
            full: false,
            notes,
            app,
        })
    }

    pub(crate) fn is(&self, call: &str) -> bool {
        self.call.to_string() == call
    }

    pub(crate) fn state(&self) -> Meeting {
        Meeting {
            call: self.call.to_string(),
            since: self.since,
            source: self.source.clone(),
            file: self.path.to_string_lossy().into_owned(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn id(&self) -> Uuid {
        self.call
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn has_lost_its_app(&self) -> bool {
        self.app.is_cancelled()
    }

    pub(crate) const fn is_over(&self, now: i64) -> bool {
        now.saturating_sub(self.since) >= LONGEST || self.full
    }

    pub(crate) fn hear(
        &mut self,
        side: ListenSide,
        words: Vec<ListenWord>,
        until: u32,
    ) -> io::Result<()> {
        let lines = self.transcript.hear(side, words, until);
        self.write(&lines, false)
    }

    pub(crate) fn finish(&mut self) -> io::Result<()> {
        let lines = self.transcript.finish();
        self.write(&lines, true)
    }

    pub(super) fn recover_tail(&self) -> io::Result<Option<PathBuf>> {
        if self.pending.is_empty() {
            return Ok(None);
        }
        let mut path = self.path.with_extension("md.part");
        match kodosi_os::fs::write_private_new(&path, &self.pending) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                path = self.path.with_extension(format!("{}.md.part", self.call));
                kodosi_os::fs::write_private_new(&path, &self.pending)?;
            }
            result => result?,
        }
        Ok(Some(path))
    }

    pub(super) fn displaced(&self) -> bool {
        match self.goes_on() {
            Ok(goes_on) => !goes_on,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    // A person or an agent can correct the transcript while it grows. Many editors put a new file there.
    fn goes_on(&self) -> io::Result<bool> {
        let metadata = fs::symlink_metadata(&self.path)?;
        Ok(metadata.is_file() && metadata.len() > 0)
    }

    fn header_only(&mut self) -> io::Result<bool> {
        let file = self.file.as_file_mut();
        file.rewind()?;
        let mut bytes = Vec::new();
        file.take(self.header.len() as u64 + 1)
            .read_to_end(&mut bytes)?;
        Ok(bytes == self.header.as_bytes()
            && self.goes_on()?
            && Handle::from_path(&self.path)? == self.file)
    }

    pub(crate) fn close(mut self) -> Ended {
        let empty = self.bytes == self.header.len() as u64;
        if empty && self.header_only().unwrap_or(false) {
            match fs::remove_file(&self.path) {
                Ok(()) => return Ended::Empty(self.path),
                Err(error) => tracing::warn!(%error, "the empty transcript of a call stays"),
            }
        }
        let notes = self.notes
            && !empty
            && !self.full
            && self.pending.is_empty()
            && self.goes_on().unwrap_or(false);
        Ended::Transcript {
            name: self.name,
            notes,
        }
    }

    fn write(&mut self, lines: &[Line], finishing: bool) -> io::Result<()> {
        for line in lines {
            let voice = match line.voice {
                Voice::You => text!("You"),
                Voice::Other(Some(number)) => {
                    text!("Speaker {number}", number = number.to_string())
                }
                Voice::Other(None) => text!("Others"),
            };
            let at = moment(
                self.since.saturating_add(i64::from(line.start)),
                self.offset,
            );
            let clock = format!("{:02}:{:02}:{:02}", at.hour(), at.minute(), at.second());
            let entry = format!(
                "**{clock} {}:** {}\n\n",
                voice.in_language(language()),
                line.text
            );
            if self.bytes + entry.len() as u64 > MOST_BYTES {
                self.full = true;
                break;
            }
            self.pending.extend_from_slice(entry.as_bytes());
            self.bytes += entry.len() as u64;
        }
        if self.pending.is_empty() && (!finishing || self.bytes == self.header.len() as u64) {
            return Ok(());
        }
        if !self.goes_on()? {
            return Err(io::Error::other("The transcript changed during recording."));
        }
        if Handle::from_path(&self.path)? != self.file {
            self.file = Handle::from_file(kodosi_os::fs::append_private(&self.path)?)?;
        }
        let file = self.file.as_file_mut();
        while !self.pending.is_empty() {
            match file.write(&self.pending) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => drop(self.pending.drain(..count)),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        if finishing {
            file.sync_all()?;
        }
        Ok(())
    }
}

/// Makes a file with this title that no other one has yet.
fn create(folder: &Path, title: &str, head: &[u8]) -> io::Result<(String, fs::File)> {
    let stem: String = title
        .chars()
        .filter(|character| !matches!(character, '/' | ':' | '\\') && !character.is_control())
        .collect();
    for copy in 1..=99 {
        let name = if copy == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem} {copy}.md")
        };
        match kodosi_os::fs::create_private_log(&folder.join(&name), head) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            created => return Ok((name, created?)),
        }
    }
    Err(io::Error::other("the folder of calls has no free name"))
}

fn moment(at: i64, offset: UtcOffset) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(at) * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, start: u32, speaker: Option<u8>) -> Vec<ListenWord> {
        text.split(' ')
            .enumerate()
            .map(|(index, word)| {
                let at = start + u32::try_from(index).unwrap() * 300;
                ListenWord {
                    text: format!(" {word}"),
                    start: at,
                    end: at + 250,
                    speaker,
                }
            })
            .collect()
    }

    #[test]
    fn a_correction_during_the_call_ends_neither_the_recording_nor_its_notes() {
        for replaced in [false, true] {
            let folder = tempfile::tempdir().unwrap();
            let mut call = Listening::start(
                folder.path(),
                "room",
                0,
                0,
                true,
                true,
                CancellationToken::new(),
            )
            .unwrap();
            call.hear(ListenSide::Others, words("Ask Jonathan.", 0, Some(0)), 2400)
                .unwrap();
            let corrected = fs::read_to_string(call.path())
                .unwrap()
                .replace("Jonathan", "Ana");
            if replaced {
                let new = call.path().with_extension("new");
                fs::write(&new, corrected).unwrap();
                fs::rename(new, call.path()).unwrap();
            } else {
                fs::write(call.path(), corrected).unwrap();
            }
            call.hear(ListenSide::Others, words("Second.", 3000, Some(0)), 5200)
                .unwrap();
            call.finish().unwrap();
            let transcript = fs::read_to_string(call.path()).unwrap();
            assert!(transcript.contains("Ask Ana."));
            assert_eq!(transcript.matches("Second.").count(), 1);
            assert!(matches!(
                call.close(),
                Ended::Transcript { notes: true, .. }
            ));
        }
    }

    #[test]
    fn a_forced_close_after_truncation_recovers_the_unsaved_tail_without_notes() {
        let folder = tempfile::tempdir().unwrap();
        let mut call = Listening::start(
            folder.path(),
            "room",
            0,
            0,
            true,
            true,
            CancellationToken::new(),
        )
        .unwrap();
        call.hear(ListenSide::Others, words("First.", 0, Some(0)), 2400)
            .unwrap();
        fs::write(call.path(), []).unwrap();
        assert!(
            call.hear(ListenSide::Others, words("Second.", 3000, Some(0)), 5200)
                .is_err()
        );
        assert!(call.finish().is_err());
        let recovered = call.recover_tail().unwrap().unwrap();
        assert_eq!(recovered, call.path().with_extension("md.part"));
        let part = fs::read_to_string(recovered).unwrap();
        assert_eq!(part.matches("Second.").count(), 1);
        assert!(matches!(
            call.close(),
            Ended::Transcript { notes: false, .. }
        ));
    }
}
