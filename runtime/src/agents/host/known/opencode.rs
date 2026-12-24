use std::time::Duration;

use super::{Flag, Known, Mode, PLAIN, Package};
use crate::agents::{
    Agent, AgentModels, Permissions,
    host::{
        Notes, OPENCODE_CONFIG, as_shell_word,
        manage::{Current, major_of, newest_release, package_version},
        models::{Cli, MOST_MODELS, model},
        opencode_config,
    },
};

pub(super) static KNOWN: Known = Known {
    install: if cfg!(windows) {
        "npm install -g @opencode/cli@latest --allow-scripts=@opencode/cli"
    } else {
        "curl -fsSL https://opencode.ai/install | bash"
    },
    brew: Some("opencode"),
    package: Some(Package {
        name: package,
        needs_script: true,
    }),
    update: Some("upgrade"),
    newest: |web, now| Box::pin(newest(web, now)),
    prompt_flag: Some("--prompt"),
    permissions: Mode {
        starts: &[(Permissions::Ask, &[]), (Permissions::Auto, &["--auto"])],
        flags: &[
            Flag::Alone("--auto", Some(Permissions::Auto)),
            Flag::Alone("--yolo", None),
            Flag::Alone("--dangerously-skip-permissions", None),
        ],
        usual: Some(Permissions::Ask),
        ..Mode::NONE
    },
    usual_permissions: Permissions::Ask,
    note_variable: OPENCODE_CONFIG,
    noted,
    lacks_note,
    models: |cli| Box::pin(models(cli)),
    ..PLAIN
};

fn package(now: &Current) -> (&'static str, &'static str) {
    match major_of(now.version.as_deref()) {
        Some(1) => ("opencode-ai", "latest"),
        _ => ("@opencode/cli", "latest"),
    }
}

async fn newest(web: &reqwest::Client, now: &Current) -> Option<String> {
    let listed = package_version(web, package(now));
    match tokio::time::timeout(Duration::from_secs(4), listed).await {
        Ok(Some(version)) => Some(version),
        _ => newest_release(web, "anomalyco/opencode").await,
    }
}

fn noted(command: &str, notes: &Notes) -> Option<String> {
    let standalone = match notes.installed.opencode_version? {
        2.. => " --standalone",
        _ => "",
    };
    let config = opencode_config(&notes.folder).filter(|_| !cfg!(windows))?;
    let config = as_shell_word(&notes.shell, &format!("{OPENCODE_CONFIG}={config}"));
    Some(format!("env {config} {command}{standalone}"))
}

fn lacks_note(_: &[String], variable: Option<&str>, notes: &Notes) -> bool {
    let config =
        opencode_config(&notes.folder).filter(|_| notes.installed.opencode_version.is_some());
    config.is_some_and(|config| variable != Some(&config))
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = cli.run(&["models"]).await.unwrap_or_default();
    let ids = listed
        .lines()
        .map(str::trim)
        .filter(|line| line.contains('/') && !line.contains(char::is_whitespace));
    AgentModels {
        models: ids
            .filter_map(|id| model(Agent::Opencode, id, id, Vec::new()))
            .take(MOST_MODELS)
            .collect(),
        efforts: Vec::new(),
    }
}
