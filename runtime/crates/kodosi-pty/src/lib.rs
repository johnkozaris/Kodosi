//! A program in a terminal of its own: how it starts, what it reads and writes, who is in front, and how it ends.
#![expect(
    unsafe_code,
    reason = "the terminals and processes of a system are reached through its C interface"
)]
#![cfg_attr(
    test,
    allow(
        clippy::expect_used,
        clippy::unwrap_used,
        reason = "tests assert preconditions via panic-on-None/Err for failure clarity"
    )
)]

#[cfg(target_os = "ios")]
compile_error!("iOS views terminals hosted elsewhere; build it with --no-default-features");

use std::path::{Path, PathBuf};

#[cfg(unix)]
mod prompt_marks;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{KodosiPty, PtyReader, open_files, process_group, process_session, process_start};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{KodosiPty, PtyReader, open_files, process_group, process_start};

type Result<T> = std::result::Result<T, KodosiError>;

#[derive(Debug, thiserror::Error)]
pub enum KodosiError {
    #[error("I/O failure: {0}")]
    Io(#[from] std::io::Error),
    #[error("failed to spawn child process: {0}")]
    Spawn(String),
    #[error("the computer has no free pseudo-terminal")]
    NoFreePty,
}

macro_rules! ghostty_version {
    () => {
        "1.4.1-dev"
    };
}

pub const TERMINAL_PROGRAM: &str = "ghostty";
pub const GHOSTTY_VERSION: &str = ghostty_version!();
pub const XTVERSION: &str = concat!("ghostty ", ghostty_version!());

const TERMINAL_VARIABLES: [(&str, &str); 4] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("TERM_PROGRAM", TERMINAL_PROGRAM),
    ("TERM_PROGRAM_VERSION", GHOSTTY_VERSION),
];

#[derive(Default)]
pub struct Foreground {
    pub group: Option<u32>,
    pub variable: Option<String>,
    pub arguments: Vec<String>,
}

/// Names a program by the words that started it, if it is one that somebody asks for.
pub type Known = fn(&[String]) -> Option<&'static str>;

/// The program of a new terminal.
#[derive(Clone, Copy)]
pub struct Start<'a> {
    pub program: &'a Path,
    pub arguments: &'a [String],
    pub directory: Option<&'a Path>,
    pub rows: u16,
    pub cols: u16,
    pub environment: &'a [(&'a str, &'a str)],
    /// The folder for the scripts with which a shell marks its prompts.
    pub prompt_marks: Option<&'a Path>,
    pub known: Known,
}

impl Start<'_> {
    fn check_directory(&self) -> Result<()> {
        match self.directory {
            Some(directory) if !directory.is_dir() => Err(KodosiError::Spawn(format!(
                "working directory does not exist or is not a directory: {}",
                directory.display()
            ))),
            _ => Ok(()),
        }
    }
}

/// How a running program was started.
pub struct ProcessStart {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    pub variables: Vec<(String, String)>,
    pub directory: PathBuf,
}

pub const CONSOLE_HOST: bool = cfg!(windows);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownStage {
    Interrupt,
    Hangup,
    Terminate,
    Force,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitOutcome {
    Reaped,
    TimedOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Read(usize),
    Wrote(usize),
}
