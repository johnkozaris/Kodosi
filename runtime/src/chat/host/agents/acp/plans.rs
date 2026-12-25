//! How much of the plan is used, which only the agent's own program says.

use std::{process::Stdio, time::Duration};

use serde_json::{Value, json};
use tokio::{io::AsyncReadExt as _, sync::mpsc};

use crate::clock::now_ms;

const PLAN_EVERY: Duration = Duration::from_secs(60);
const PLAN_TIME: Duration = Duration::from_secs(20);
const MOST_PLAN: u64 = 1024 * 1024;

/// Reads the plan each time that somebody asks, at most once a minute.
pub(super) async fn read_plans(
    program: String,
    mut requests: mpsc::Receiver<()>,
    events: mpsc::Sender<Value>,
) {
    let mut opening = true;
    while requests.recv().await.is_some() {
        if let Some(usage) = plan_of(&program).await
            && events
                .send(json!({"k": "usage", "t": now_ms(), "usage": usage}))
                .await
                .is_err()
        {
            return;
        }
        if !opening {
            tokio::time::sleep(PLAN_EVERY).await;
        }
        opening = false;
    }
}

async fn plan_of(program: &str) -> Option<Value> {
    let mut child = tokio::process::Command::new(program)
        .args(["usage", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let mut printed = Vec::new();
    let output = child.stdout.take()?;
    tokio::time::timeout(PLAN_TIME, output.take(MOST_PLAN).read_to_end(&mut printed))
        .await
        .ok()?
        .ok()?;
    printed
        .split(|byte| *byte == b'\n')
        .find_map(|line| serde_json::from_slice(line).ok())
}
