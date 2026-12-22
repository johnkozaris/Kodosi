//! What a person reads when an install or an update did not work.

use std::path::Path;

use tokio::io::{AsyncRead, AsyncReadExt as _};

use super::{Agent, AgentTaskKind, setup};
use crate::text::{Text, without_escapes};

const MOST_BYTES: usize = 64 * 1024;
const MOST_SAID: usize = 240;
const NAMES_A_FAILURE: [&str; 7] = [
    "error",
    "fail",
    "fatal",
    "denied",
    "not found",
    "cannot",
    "unable",
];

pub(super) struct Failure {
    pub(super) message: Text,
    /// The command to try by hand.
    pub(super) typed: Option<String>,
}

impl From<Text> for Failure {
    fn from(message: Text) -> Self {
        Self {
            message,
            typed: None,
        }
    }
}

pub(super) fn not_on_path(agent: Agent, home: &Path) -> Text {
    let program = home.join(".local/bin").join(agent.program());
    let agent = agent.label();
    if cfg!(unix) && program.is_file() {
        return text!(
            "{agent} installed in ~/.local/bin, which is not in this computer's PATH yet.",
            agent = agent
        );
    }
    text!(
        "{agent} finished installing, but this computer's shell cannot find it yet.",
        agent = agent
    )
}

/// The end of what a program says.
pub(super) async fn read_tail(stream: Option<impl AsyncRead + Unpin>) -> String {
    let mut tail = Vec::new();
    if let Some(mut stream) = stream {
        let mut chunk = [0_u8; 4096];
        while let Ok(count @ 1..) = stream.read(&mut chunk).await {
            tail.extend_from_slice(&chunk[..count]);
            tail.drain(..tail.len().saturating_sub(MOST_BYTES));
        }
    }
    String::from_utf8_lossy_owned(tail)
}

pub(super) fn failure_text(agent: Agent, kind: AgentTaskKind) -> Text {
    let agent = agent.label();
    match kind {
        AgentTaskKind::Install => text!("{agent} could not be installed.", agent = agent),
        AgentTaskKind::Update => text!("{agent} could not be updated.", agent = agent),
    }
}

pub(super) fn failure(
    agent: Agent,
    kind: AgentTaskKind,
    err: &str,
    out: &str,
    typed: String,
) -> Failure {
    if err.contains("ESTRICTALLOWSCRIPTS") {
        return setup::blocked("npm", agent).into();
    }
    let label = agent.label();
    let all = format!("{err}\n{out}").to_ascii_lowercase();
    let names = |phrases: &[&str], word: &[&str]| {
        phrases.iter().any(|phrase| all.contains(phrase))
            || all
                .split(|letter: char| !letter.is_ascii_alphanumeric())
                .any(|own| word.contains(&own))
    };
    let refused = [
        "permission denied",
        "operation not permitted",
        "requires elevation",
    ];
    let unreachable = [
        "could not resolve host",
        "failed to connect",
        "network is unreachable",
        "timed out",
    ];
    let message = if names(&refused, &["eacces", "sudo"]) {
        text!(
            "This computer did not allow changing {agent}.",
            agent = label
        )
    } else if names(&unreachable, &["dns"]) {
        return text!(
            "Could not reach the download server for {agent}.",
            agent = label
        )
        .into();
    } else {
        match (said(err, out), kind) {
            (Some(said), AgentTaskKind::Install) => text!(
                "{agent} could not be installed: {said}",
                agent = label,
                said = said
            ),
            (Some(said), AgentTaskKind::Update) => text!(
                "{agent} could not be updated: {said}",
                agent = label,
                said = said
            ),
            (None, _) => failure_text(agent, kind),
        }
    };
    Failure {
        message,
        typed: Some(typed),
    }
}

/// The last line that names a failure, or else the last one.
fn said(err: &str, out: &str) -> Option<String> {
    let lines = |text: &str| text.lines().rev().map(shown).collect::<Vec<_>>();
    let (err, out) = (lines(err), lines(out));
    let mut all = err.iter().chain(&out).filter(|line| !line.is_empty());
    let names_a_failure = |line: &&String| {
        let line = line.to_ascii_lowercase();
        NAMES_A_FAILURE.iter().any(|word| line.contains(word))
    };
    let last = all.clone().next();
    all.find(names_a_failure).or(last).cloned()
}

fn shown(line: &str) -> String {
    let mut drawn = line.split('\r').rev();
    let last = drawn.find(|part| !part.trim().is_empty());
    let mut plain = without_escapes(last.unwrap_or_default());
    plain.retain(|letter| !letter.is_control());
    let plain = plain.trim();
    if plain.len() > MOST_SAID {
        format!("{}…", &plain[..plain.floor_char_boundary(MOST_SAID)])
    } else {
        plain.to_owned()
    }
}
