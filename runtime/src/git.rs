//! Asks Git on this computer, with an end to how much it answers.

use std::{path::Path, process::Stdio, time::Duration};

use tokio::io::AsyncReadExt as _;

use crate::{Error, Result};

const COMMAND_BYTES: usize = 64 * 1024;

pub(crate) async fn origin(folder: &Path) -> Option<String> {
    tokio::time::timeout(
        Duration::from_secs(3),
        run(folder, &["remote", "get-url", "origin"]),
    )
    .await
    .ok()?
    .ok()
    .filter(|remote| !remote.is_empty())
}

/// Single lines of Git metadata. Spaces can be part of a path.
pub(crate) async fn run(directory: &Path, args: &[&str]) -> Result<String> {
    let mut bytes = read(directory, args, COMMAND_BYTES).await?;
    if bytes.len() > COMMAND_BYTES {
        return Err(Error::Invalid("Git output exceeds its limit.".into()));
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    String::from_utf8(bytes).map_err(|_| Error::Invalid("Git output is not UTF-8.".into()))
}

/// Return one extra byte on overflow so callers can distinguish a partial preview.
pub(crate) async fn read(directory: &Path, args: &[&str], most: usize) -> Result<Vec<u8>> {
    let unavailable = || Error::Refused(text!("Git is not available on this computer."));
    let mut git = kodosi_os::process::spawn_helper(
        tokio::process::Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )
    .map_err(|_| unavailable())?;
    let stdout = git.child.stdout.take().ok_or_else(unavailable)?;
    let mut stderr = git.child.stderr.take().ok_or_else(unavailable)?;
    let mut output = Vec::new();
    let mut complaint = Vec::new();
    // Drain both pipes in the lifetime of this command, including when cancelled.
    tokio::try_join!(
        async {
            stdout
                .take(most as u64 + 1)
                .read_to_end(&mut output)
                .await?;
            if output.len() > most {
                drop(git.start_kill());
            }
            Ok::<_, std::io::Error>(())
        },
        async {
            (&mut stderr)
                .take(COMMAND_BYTES as u64)
                .read_to_end(&mut complaint)
                .await?;
            tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await
        }
    )?;
    let status = git.wait().await?;
    if status.success() || output.len() > most {
        return Ok(output);
    }
    let message = String::from_utf8_lossy(&complaint);
    Err(Error::Invalid(
        message
            .lines()
            .find_map(|line| {
                line.strip_prefix("fatal: ")
                    .or_else(|| line.strip_prefix("error: "))
            })
            .or_else(|| message.lines().last())
            .unwrap_or("Git refused the command.")
            .to_owned(),
    ))
}
