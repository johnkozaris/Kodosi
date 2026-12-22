use std::{
    path::PathBuf,
    str,
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use super::{
    status::{BlockedKind, ProgramState, ProgramStatusReport},
    types::{CellPixels, Checkpoint, TerminalLook, TerminalSize, is_valid_folder, snapshot_limits},
};
use crate::{Error, Result};
use ghostty_vt::{
    ColorScheme, Colors, CompressionProgress, ContextSignal, Effect, ProgramStatusKind,
    ProgramStatusState, ProgressState, Terminal, TerminalPolicy,
};
use tokio::sync::oneshot;

const COMPRESSION_IDLE: Duration = Duration::from_secs(2);
/// `ConPTY` assumes a blank viewport, so `CSI 22 J` first scrolls a restored screen into scrollback.
const CONSOLE_START: &[u8] = b"\x1b[22J\x1b[H";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TerminalEffect {
    PtyWrite(Vec<u8>),
    Bell,
    Title(String),
    DesktopNotification { title: String, body: String },
    Cwd(PathBuf),
    ProgramStatus(ProgramStatusReport),
    Progress(ProgramStatusReport),
    Context(ContextSignal),
    Reset,
}

type Job = Box<dyn FnOnce(&mut SessionTerminal) + Send>;

/// Ghostty's terminal cannot leave its thread, so the work goes there.
pub(super) struct SessionTerminalHandle {
    jobs: mpsc::Sender<Job>,
}

impl SessionTerminalHandle {
    pub(super) fn spawn(size: TerminalSize, screen: Vec<u8>, look: TerminalLook) -> Result<Self> {
        let (jobs, waiting) = mpsc::channel();
        let (started, start) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("kodosi-terminal-authority".to_owned())
            .spawn(move || {
                let terminal = SessionTerminal::showing(size.rows(), size.cols(), &screen, look);
                drop(screen);
                match terminal {
                    Ok(terminal) => {
                        if started.send(Ok(())).is_ok() {
                            terminal.serve(&waiting);
                        }
                    }
                    Err(error) => drop(started.send(Err(error))),
                }
            })
            .map_err(|error| {
                Error::Other(format!(
                    "failed to spawn terminal authority thread: {error}"
                ))
            })?;
        start.recv().map_err(|_| gone())??;
        Ok(Self { jobs })
    }

    pub(super) async fn ask<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut SessionTerminal) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(Box::new(move |terminal| drop(reply.send(job(terminal)))))
            .map_err(|_| gone())?;
        answer.await.map_err(|_| gone())?
    }
}

fn gone() -> Error {
    Error::Other("terminal authority thread is no longer available".to_owned())
}

const DARK: Colors = Colors {
    foreground: [0xe8, 0xe1, 0xd9],
    background: [0x0d, 0x0b, 0x09],
    cursor: [0xcc, 0x7a, 0x45],
    ansi: [
        [0x1a, 0x16, 0x13],
        [0xc4, 0x40, 0x40],
        [0x52, 0xb3, 0x6b],
        [0xc4, 0x99, 0x3d],
        [0x5d, 0x8e, 0xc7],
        [0xb0, 0x6d, 0xba],
        [0x5d, 0xaf, 0xa6],
        [0xc4, 0xb8, 0xa8],
        [0x8c, 0x7a, 0x6f],
        [0xd6, 0x60, 0x60],
        [0x6d, 0xcc, 0x85],
        [0xd6, 0xb3, 0x5d],
        [0x7d, 0xaa, 0xd9],
        [0xc8, 0x8d, 0xd0],
        [0x7d, 0xc7, 0xbe],
        [0xe8, 0xe1, 0xd9],
    ],
};

const LIGHT: Colors = Colors {
    foreground: [0x2a, 0x1d, 0x15],
    background: [0xfa, 0xf6, 0xee],
    cursor: [0xb8, 0x5a, 0x26],
    ansi: [
        [0x2a, 0x1d, 0x15],
        [0xb2, 0x3a, 0x32],
        [0x2f, 0x7d, 0x54],
        [0x7e, 0x5e, 0x12],
        [0x2e, 0x64, 0xa8],
        [0x8f, 0x3f, 0x9c],
        [0x1f, 0x7a, 0x74],
        [0x7d, 0x6b, 0x5f],
        [0x5e, 0x4d, 0x42],
        [0xc4, 0x45, 0x3b],
        [0x3a, 0x8f, 0x60],
        [0x94, 0x70, 0x1a],
        [0x3a, 0x74, 0xbe],
        [0xa2, 0x4d, 0xb0],
        [0x2a, 0x8f, 0x88],
        [0x9a, 0x87, 0x78],
    ],
};

pub(super) struct SessionTerminal {
    terminal: Terminal,
    activity: u64,
    compress_at: Option<Instant>,
}

impl SessionTerminal {
    fn new(rows: u16, cols: u16, look: TerminalLook) -> Result<Self> {
        let mut terminal = Terminal::new(
            cols,
            rows,
            TerminalPolicy {
                console: kodosi_pty::CONSOLE_HOST,
            },
        )
        .map_err(terminal_error)?;
        terminal
            .report_version(kodosi_pty::XTVERSION)
            .map_err(terminal_error)?;
        let mut session = Self {
            terminal,
            activity: 0,
            compress_at: None,
        };
        session.take_look(look)?;
        Ok(session)
    }

    fn showing(rows: u16, cols: u16, screen: &[u8], look: TerminalLook) -> Result<Self> {
        let mut session = Self::new(rows, cols, look)?;
        if screen.is_empty() {
            return Ok(session);
        }
        let mut shown = session.terminal.write(screen);
        if kodosi_pty::CONSOLE_HOST && shown.is_ok() {
            shown = session.terminal.write(CONSOLE_START);
        }
        if shown.is_err() {
            session = Self::new(rows, cols, look)?;
        }
        Ok(session)
    }

    fn serve(mut self, jobs: &mpsc::Receiver<Job>) {
        loop {
            let job = match self.compress_at {
                Some(at) => jobs.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match job {
                Ok(job) => job(&mut self),
                Err(RecvTimeoutError::Timeout) if self.compress().is_ok() => {}
                Err(_) => return,
            }
        }
    }

    fn changed(&mut self) -> Result<()> {
        let activity = self
            .terminal
            .compression_activity()
            .map_err(terminal_error)?;
        if activity != self.activity {
            self.activity = activity;
            self.compress_at = Some(Instant::now() + COMPRESSION_IDLE);
        }
        Ok(())
    }

    fn compress(&mut self) -> Result<()> {
        let progress = self
            .terminal
            .compress_incremental()
            .map_err(terminal_error)?;
        self.compress_at = match progress {
            CompressionProgress::Pending => Some(Instant::now()),
            CompressionProgress::Complete | CompressionProgress::Unsupported => None,
        };
        Ok(())
    }

    fn take_look(&mut self, look: TerminalLook) -> Result<()> {
        let (colors, scheme) = match look {
            TerminalLook::Dark => (&DARK, ColorScheme::Dark),
            TerminalLook::Light => (&LIGHT, ColorScheme::Light),
        };
        self.terminal
            .set_default_colors(colors)
            .map_err(terminal_error)?;
        self.terminal
            .set_color_scheme(scheme)
            .map_err(terminal_error)
    }

    pub(super) fn change_look(&mut self, look: TerminalLook) -> Result<Vec<u8>> {
        self.take_look(look)?;
        self.terminal.color_scheme_report().map_err(terminal_error)
    }

    pub(super) fn process_output(&mut self, bytes: &[u8]) -> Result<Vec<TerminalEffect>> {
        let outcome = self.terminal.write_outcome(bytes).map_err(terminal_error)?;
        self.changed()?;
        if outcome.processing_failed {
            return Err(Error::Other(
                "terminal parser failed to apply output".to_owned(),
            ));
        }
        Ok(outcome
            .effects
            .into_iter()
            .filter_map(convert_effect)
            .collect())
    }

    /// Returns what the terminal reports to its program about the new size.
    pub(super) fn resize(&mut self, size: TerminalSize, cell: CellPixels) -> Result<Vec<Vec<u8>>> {
        let effects = self
            .terminal
            .resize(size.cols(), size.rows(), cell.width, cell.height)
            .map_err(terminal_error)?;
        self.changed()?;
        effects
            .into_iter()
            .filter_map(convert_effect)
            .map(|effect| match effect {
                TerminalEffect::PtyWrite(bytes) => Ok(bytes),
                other => Err(Error::Other(format!(
                    "terminal resize emitted non-PTY effect: {other:?}"
                ))),
            })
            .collect()
    }

    pub(super) fn checkpoint(
        &mut self,
        history: bool,
        image_data_bytes: u64,
    ) -> Result<Checkpoint> {
        let limits = snapshot_limits(image_data_bytes);
        let snapshot = match history.then(|| self.terminal.snapshot(limits)) {
            None | Some(Err(ghostty_vt::Error::LimitExceeded)) => {
                self.terminal.visible_snapshot(limits)
            }
            Some(full) => full,
        }
        .map_err(terminal_error)?;
        let checkpoint = Checkpoint::new(snapshot, kodosi_pty::CONSOLE_HOST)
            .map_err(|error| Error::Other(format!("terminal checkpoint failed: {error}")))?;
        self.compress_at = Some(Instant::now() + COMPRESSION_IDLE);
        Ok(checkpoint)
    }

    pub(super) fn focus(&mut self, focused: bool) -> Result<Vec<u8>> {
        self.terminal.encode_focus(focused).map_err(terminal_error)
    }

    pub(super) fn paste(&mut self, text: &str) -> Result<Vec<u8>> {
        self.terminal
            .encode_paste(text)
            .map_err(|error| match error {
                ghostty_vt::Error::InvalidValue => Error::Refused(text!(
                    "This terminal cannot safely paste these line breaks or control characters."
                )),
                other => terminal_error(other),
            })
    }

    pub(super) fn text(&mut self, history: bool) -> Result<String> {
        self.terminal.text(history).map_err(terminal_error)
    }

    pub(super) fn primary_history(&mut self) -> Result<Vec<u8>> {
        self.terminal.primary_history().map_err(terminal_error)
    }

    pub(super) fn cursor_at_prompt(&mut self) -> Result<bool> {
        let state = self.terminal.state().map_err(terminal_error)?;
        Ok(state.cursor_at_prompt)
    }
}

fn convert_effect(effect: Effect) -> Option<TerminalEffect> {
    match effect {
        Effect::PtyWrite(bytes) => Some(TerminalEffect::PtyWrite(bytes)),
        Effect::Bell => Some(TerminalEffect::Bell),
        Effect::Title(bytes) => Some(TerminalEffect::Title(String::from_utf8_lossy_owned(bytes))),
        Effect::Pwd(bytes) => parse_cwd(&bytes).map(TerminalEffect::Cwd),
        Effect::DesktopNotification { title, body } => Some(TerminalEffect::DesktopNotification {
            title: String::from_utf8_lossy_owned(title),
            body: String::from_utf8_lossy_owned(body),
        }),
        Effect::ProgramStatus(status) => program_status(status).map(TerminalEffect::ProgramStatus),
        Effect::Progress { state, progress } => {
            Some(TerminalEffect::Progress(ProgramStatusReport {
                id: String::new(),
                state: match state {
                    ProgressState::Remove => None,
                    ProgressState::Error => Some(ProgramState::Error),
                    ProgressState::Set | ProgressState::Indeterminate | ProgressState::Pause => {
                        Some(ProgramState::Working)
                    }
                },
                kind: None,
                progress: progress.filter(|_| state != ProgressState::Indeterminate),
                app: None,
                title: None,
                message: None,
            }))
        }
        Effect::Context(signal) => Some(TerminalEffect::Context(signal)),
        Effect::Reset => Some(TerminalEffect::Reset),
    }
}

fn program_status(status: ghostty_vt::ProgramStatus) -> Option<ProgramStatusReport> {
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).ok();
    let optional = |bytes: Vec<u8>| text(bytes).map(|text| (!text.is_empty()).then_some(text));
    Some(ProgramStatusReport {
        id: text(status.id)?,
        state: match status.state {
            ProgramStatusState::Idle => Some(ProgramState::Idle),
            ProgramStatusState::Working => Some(ProgramState::Working),
            ProgramStatusState::Done => Some(ProgramState::Done),
            ProgramStatusState::Blocked => Some(ProgramState::Blocked),
            ProgramStatusState::Error => Some(ProgramState::Error),
            ProgramStatusState::Clear => None,
        },
        kind: status.kind.map(|kind| match kind {
            ProgramStatusKind::Permission => BlockedKind::Permission,
            ProgramStatusKind::Question => BlockedKind::Question,
            ProgramStatusKind::Auth => BlockedKind::Auth,
        }),
        progress: status.progress,
        app: optional(status.app)?,
        title: optional(status.title)?,
        message: optional(status.message)?,
    })
}

fn parse_cwd(raw: &[u8]) -> Option<PathBuf> {
    let text = str::from_utf8(raw).ok()?;
    let path = if let Some(rest) = text.strip_prefix("file://") {
        let slash = rest.find('/')?;
        let decoded = String::from_utf8(percent_decode(&rest.as_bytes()[slash..])?).ok()?;
        kodosi_os::fs::path_from_file_url(&rest[..slash], &decoded)?
    } else {
        PathBuf::from(text.strip_circumfix('"', '"').unwrap_or(text))
    };
    (path.is_absolute() && path.to_str().is_some_and(is_valid_folder)).then_some(path)
}

fn percent_decode(encoded: &[u8]) -> Option<Vec<u8>> {
    let mut output = Vec::with_capacity(encoded.len());
    let mut index = 0;
    while index < encoded.len() {
        if encoded[index] == b'%' {
            let end = index.checked_add(3)?;
            if end > encoded.len() {
                return None;
            }
            output
                .push(u8::from_str_radix(str::from_utf8(&encoded[index + 1..end]).ok()?, 16).ok()?);
            index = end;
        } else {
            output.push(encoded[index]);
            index += 1;
        }
    }
    Some(output)
}

fn terminal_error(error: ghostty_vt::Error) -> Error {
    Error::Other(format!("terminal authority failed: {error}"))
}

#[cfg(test)]
#[path = "emulator_tests.rs"]
mod tests;
