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

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

#[cfg(unix)]
mod prompt_marks;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::{KodosiPty, PtyReader, open_files, process_group, process_session, process_start};
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{KodosiPty, PtyReader, process_start};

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

const REST_OF_WRITE: Duration = Duration::from_millis(4);

#[cfg(not(target_os = "macos"))]
impl PtyReader {
    pub async fn read_rest(&mut self, buf: &mut [u8], mut filled: usize) -> usize {
        const PIECE: usize = 4095;
        const NEXT_PIECE: Duration = Duration::from_millis(1);
        if cfg!(windows) || filled < PIECE || filled >= buf.len() {
            return filled;
        }
        let rest = async {
            while let Ok(Ok(count)) =
                tokio::time::timeout(NEXT_PIECE, self.read(&mut buf[filled..])).await
            {
                filled += count;
                if count < PIECE || filled == buf.len() {
                    break;
                }
            }
        };
        drop(tokio::time::timeout(REST_OF_WRITE, rest).await);
        filled
    }
}

#[derive(Default)]
pub struct Foreground {
    pub group: Option<u32>,
    pub variable: Option<String>,
    pub arguments: Vec<String>,
}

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

#[cfg(windows)]
pub const fn process_group(_pid: u32) -> Option<u32> {
    None
}

#[cfg(windows)]
pub const fn open_files(_group: u32) -> Option<Vec<PathBuf>> {
    None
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

fn program_identity(arguments: &[String]) -> Option<&'static str> {
    let executable = Path::new(arguments.first()?).file_name()?.to_str()?;
    if executable == "kodosi" && arguments.get(1).is_some_and(|action| action == "acp") {
        let agent = arguments.iter().position(|argument| argument == "--")?;
        return program_identity(&arguments[agent + 1..]);
    }
    let candidate = if matches!(executable, "node" | "bun" | "deno") {
        arguments
            .iter()
            .skip(1)
            .find(|argument| !argument.starts_with('-'))?
            .as_str()
    } else {
        arguments.first()?.as_str()
    };
    let basename = Path::new(candidate).file_name()?.to_str()?;
    match basename {
        "claude" => Some("claude"),
        "copilot" => Some("copilot"),
        "codex" | "codex.js" => Some("codex"),
        "opencode" => Some("opencode"),
        "agy" => Some("antigravity"),
        "cursor-agent" | "agent" if basename == "cursor-agent" || candidate.contains("cursor") => {
            Some("cursor")
        }
        _ if candidate.contains("@anthropic-ai/claude-code/") => Some("claude"),
        _ if candidate.contains("@github/copilot/") => Some("copilot"),
        _ if candidate.contains("@openai/codex/") => Some("codex"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::program_identity;

    #[test]
    fn provider_identity_uses_executable_not_prompt_arguments() {
        for (arguments, expected) in [
            (vec!["/opt/bin/claude"], Some("claude")),
            (vec!["claude"], Some("claude")),
            (
                vec!["node", "/lib/node_modules/@github/copilot/index.js"],
                Some("copilot"),
            ),
            (
                vec!["node", "/lib/node_modules/@openai/codex/bin/codex.js"],
                Some("codex"),
            ),
            (vec!["/opt/bin/cursor-agent"], Some("cursor")),
            (vec!["/home/ana/.local/bin/agy"], Some("antigravity")),
            (
                vec!["node", "/opt/lib/node_modules/opencode-ai/bin/opencode"],
                Some("opencode"),
            ),
            (
                vec!["kodosi", "acp", "--mode=", "--", "agy", "acp"],
                Some("antigravity"),
            ),
            (vec!["kodosi", "acp", "--", "/bin/zsh"], None),
            (vec!["/bin/zsh", "-c", "claude"], None),
            (vec!["/usr/bin/printf", "claude"], None),
            (vec!["node"], None),
        ] {
            assert_eq!(
                program_identity(&arguments.into_iter().map(str::to_owned).collect::<Vec<_>>()),
                expected
            );
        }
    }
}
