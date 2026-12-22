//! What a person reads when an install or an update did not work.

use super::*;

const MAX_OUTPUT_BYTES: usize = 64 * 1024;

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

pub(super) fn installed_not_on_path_note(agent: Agent, home: &Path) -> Text {
    #[cfg(unix)]
    {
        let local_bin = home.join(".local").join("bin").join(agent.program());
        if local_bin.is_file() {
            return text!(
                "{agent} installed in ~/.local/bin, which is not in this computer's PATH yet.",
                agent = agent.label()
            );
        }
    }
    #[cfg(not(unix))]
    let _ = home;
    text!(
        "{agent} finished installing, but this computer's shell cannot find it yet.",
        agent = agent.label()
    )
}

pub(super) async fn read_tail(stream: Option<impl tokio::io::AsyncRead + Unpin>) -> Vec<u8> {
    let mut tail = Vec::new();
    if let Some(mut stream) = stream {
        let mut chunk = [0_u8; 4096];
        while let Ok(count) = stream.read(&mut chunk).await {
            if count == 0 {
                break;
            }
            append_tail(&mut tail, &chunk[..count], MAX_OUTPUT_BYTES);
        }
    }
    tail
}

fn append_tail(buf: &mut Vec<u8>, chunk: &[u8], limit: usize) {
    if chunk.len() >= limit {
        buf.clear();
        buf.extend_from_slice(&chunk[chunk.len() - limit..]);
        return;
    }
    let total = buf.len().saturating_add(chunk.len());
    if total > limit {
        buf.drain(..total - limit);
    }
    buf.extend_from_slice(chunk);
}

pub(super) fn failure_text(agent: Agent, kind: AgentTaskKind) -> Text {
    match kind {
        AgentTaskKind::Install => {
            text!("{agent} could not be installed.", agent = agent.label())
        }
        AgentTaskKind::Update => {
            text!("{agent} could not be updated.", agent = agent.label())
        }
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
    let all = format!("{err}\n{out}").to_ascii_lowercase();
    let words: Vec<&str> = all
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .collect();
    let names = |phrases: &[&str], whole: &[&str]| {
        phrases.iter().any(|phrase| all.contains(phrase))
            || whole.iter().any(|word| words.contains(word))
    };
    let message = if names(
        &[
            "permission denied",
            "operation not permitted",
            "requires elevation",
        ],
        &["eacces", "sudo"],
    ) {
        text!(
            "This computer did not allow changing {agent}.",
            agent = agent.label()
        )
    } else if names(
        &[
            "could not resolve host",
            "failed to connect",
            "network is unreachable",
            "timed out",
        ],
        &["dns"],
    ) {
        return text!(
            "Could not reach the download server for {agent}.",
            agent = agent.label()
        )
        .into();
    } else {
        match (said(err, out), kind) {
            (Some(said), AgentTaskKind::Install) => text!(
                "{agent} could not be installed: {said}",
                agent = agent.label(),
                said = said
            ),
            (Some(said), AgentTaskKind::Update) => text!(
                "{agent} could not be updated: {said}",
                agent = agent.label(),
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

fn said(err: &str, out: &str) -> Option<String> {
    let lines = |text: &str| -> Vec<String> {
        text.lines()
            .map(shown)
            .filter(|line| !line.is_empty())
            .collect()
    };
    let (err, out) = (lines(err), lines(out));
    let names_a_failure = |line: &&String| {
        let line = line.to_ascii_lowercase();
        NAMES_A_FAILURE.iter().any(|word| line.contains(word))
    };
    [&err, &out]
        .into_iter()
        .find_map(|lines| lines.iter().rev().find(names_a_failure))
        .or_else(|| err.last())
        .or_else(|| out.last())
        .cloned()
}

fn shown(line: &str) -> String {
    let last = line
        .split('\r')
        .rfind(|part| !part.trim().is_empty())
        .unwrap_or_default();
    let plain: String = without_escapes(last)
        .chars()
        .filter(|letter| !letter.is_control())
        .collect();
    let plain = plain.trim();
    if plain.len() > MOST_SAID {
        format!("{}…", &plain[..plain.floor_char_boundary(MOST_SAID)])
    } else {
        plain.to_owned()
    }
}
