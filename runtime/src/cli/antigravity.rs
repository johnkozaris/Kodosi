//! What Antigravity CLI runs: the title of its window and the first note of a conversation.

use std::{
    io::{self, IsTerminal as _, Write as _},
    time::Duration,
};

use serde_json::{Value, json};

use super::this_session;
use crate::Result;

/// Antigravity CLI ignores an empty title, so a space clears an earlier one.
pub(super) async fn title() -> Result<()> {
    use io::Read as _;
    const MOST_BYTES: u64 = 64 * 1024;
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take(MOST_BYTES)
        .read_to_end(&mut input)?;
    let state = serde_json::from_slice::<Value>(&input).unwrap_or_default();
    let own = kodosi_os::fs::home_dir()
        .ok()
        .and_then(|home| crate::agents::antigravity_title_command(&home));
    let title = match own {
        None => antigravity_title(&state),
        Some(crate::agents::OwnTitle::Off) => String::new(),
        Some(crate::agents::OwnTitle::Command(command)) => own_title(&command, &input).await,
    };
    print_title(&title)?;
    if let Some(session) = this_session() {
        let conversation = state
            .get("conversation_id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let status = json!({"email": state.get("email"), "quota": state.get("quota")});
        crate::chat::report_shown(&session, conversation, &status).await;
    }
    Ok(())
}

fn print_title(title: &str) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(title.as_bytes())?;
    out.flush()
}

#[cfg(not(windows))]
fn title_shell(command: &str) -> tokio::process::Command {
    let mut shell = tokio::process::Command::new("sh");
    shell.arg("-c").arg(command);
    shell
}

#[cfg(windows)]
fn title_shell(command: &str) -> tokio::process::Command {
    let command = match (command.strip_prefix('~'), kodosi_os::fs::home_dir()) {
        (Some(rest), Ok(home)) => format!("{}{rest}", home.display()),
        _ => command.to_owned(),
    };
    let mut shell = tokio::process::Command::new("cmd");
    // cmd parses its raw command line, which argument quoting would change.
    shell.arg("/c").raw_arg(command);
    shell
}

fn antigravity_title(state: &Value) -> String {
    state
        .get("conversation_title")
        .and_then(Value::as_str)
        .and_then(|raw| {
            let line = raw
                .split(['\r', '\n'])
                .map(str::trim)
                .find(|part| !part.is_empty())?;
            crate::terminal::title_words(line)
        })
        .unwrap_or_else(|| " ".to_owned())
}

async fn own_title(command: &str, input: &[u8]) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    const OWN_TIME: Duration = Duration::from_secs(4);
    const MOST_TITLE: u64 = 4 * 1024;
    let mut shell = title_shell(command);
    let ran = async {
        let mut child = shell
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .ok()?;
        let mut given = child.stdin.take()?;
        let output = child.stdout.take()?;
        let ((), printed) = tokio::join!(
            async {
                drop(given.write_all(input).await);
                drop(given);
            },
            async {
                let mut printed = Vec::new();
                output
                    .take(MOST_TITLE)
                    .read_to_end(&mut printed)
                    .await
                    .ok()
                    .map(|_| printed)
            }
        );
        printed
    };
    tokio::time::timeout(OWN_TIME, ran)
        .await
        .ok()
        .flatten()
        .map_or_default(|printed| String::from_utf8_lossy(&printed).into_owned())
}

pub(super) fn context() -> Result<()> {
    use io::Read as _;
    const MOST_BYTES: u64 = 64 * 1024;
    if !io::stdin().is_terminal() {
        drop(io::copy(
            &mut io::stdin().lock().take(MOST_BYTES),
            &mut io::sink(),
        ));
    }
    let reply = agy_session_start(this_session().is_some());
    let mut out = io::stdout().lock();
    out.write_all(reply.as_bytes())?;
    out.flush()?;
    Ok(())
}

fn agy_session_start(in_kodosi: bool) -> String {
    if !in_kodosi {
        return "{}".to_owned();
    }
    json!({
        "injectSteps": [{
            "systemMessage": {
                "systemMessage": crate::agents::CONTEXT.trim()
            }
        }]
    })
    .to_string()
}
