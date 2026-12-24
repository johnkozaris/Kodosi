use std::path::Path;

use serde_json::Value;

use super::{Chat, Flag, Known, Mode, ModelLine, PLAIN, Plan};
use crate::agents::{
    Agent, AgentModel, AgentModels, Output, Permissions, UsageLimit,
    host::{
        manage::page,
        models::{Cli, MOST_MODELS, model},
        read_json,
        server::Process,
        usage::{
            MOST_ACCOUNT_CHARS, PlanReading, SESSION_MINUTES, WEEK_MINUTES, limit, moment,
            scope_name,
        },
    },
};

const ASK: &str = r#"{"agentMode":""}"#;
const QUIET: &str = r#"{"verbosity":"low","showTips":false,"showFeedbackSurvey":false}"#;
const DETAILED: &str = r#"{"verbosity":"high","showThinking":true}"#;
const TITLE: &str = r#"{"title":{"command":"kodosi internal-title","type":"command"}}"#;
const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const PLATFORM: Option<&str> = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("darwin_arm64")
} else if cfg!(all(windows, target_arch = "x86_64")) {
    Some("windows_amd64")
} else if cfg!(all(windows, target_arch = "aarch64")) {
    Some("windows_arm64")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux_amd64")
} else {
    None
};

pub(super) static KNOWN: Known = Known {
    install: if cfg!(windows) {
        "irm https://antigravity.google/cli/install.ps1 | iex"
    } else {
        "curl -fsSL https://antigravity.google/cli/install.sh | bash"
    },
    newest: |web, _| Box::pin(newest(web)),
    prompt_flag: Some("-i"),
    effort_flag: Some(("--effort", "")),
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &["--settings", ASK]),
            (Permissions::Auto, &["--mode", "auto"]),
            (
                Permissions::Unrestricted,
                &["--dangerously-skip-permissions"],
            ),
        ],
        lines: &[
            (Permissions::Ask, "/mode default"),
            (Permissions::Auto, "/mode auto"),
        ],
        flags: &[
            Flag::Alone(
                "--dangerously-skip-permissions",
                Some(Permissions::Unrestricted),
            ),
            Flag::Word(
                "--mode",
                "",
                &[("auto", Permissions::Auto), ("", Permissions::Ask)],
            ),
            Flag::Member(
                "--settings",
                "{",
                "agentMode",
                &[("auto", Permissions::Auto), ("", Permissions::Ask)],
            ),
            Flag::Alone("--sandbox", None),
        ],
        ..Mode::NONE
    },
    usual_permissions: Permissions::Auto,
    output: Mode {
        starts: &[
            (Output::Quiet, &["--settings", QUIET]),
            (Output::Standard, &[]),
            (Output::Detailed, &["--settings", DETAILED]),
        ],
        flags: &[Flag::Member(
            "--settings",
            "{",
            "verbosity",
            &[("low", Output::Quiet), ("high", Output::Detailed)],
        )],
        usual: Some(Output::Standard),
        ..Mode::NONE
    },
    always: &["--settings", TITLE],
    model_line: Some(ModelLine::Apart),
    resume: if cfg!(unix) { Some("--resume") } else { None },
    starts_at: [
        &[
            "-r",
            "--resume",
            "--conversation",
            "-i",
            "--prompt-interactive",
        ],
        &["-c", "--continue"],
    ],
    chat: if cfg!(unix) { Chat::Served } else { Chat::None },
    prepare: |launcher, _, _| launcher.mount_plugin(true),
    models: |cli| Box::pin(models(cli)),
    plan: Some(Plan {
        arguments: &["usage", "--json"],
        is_asked: false,
        read: |process| Box::pin(plan(process)),
    }),
    ..PLAIN
};

async fn newest(web: &reqwest::Client) -> Option<String> {
    let manifests =
        "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests";
    let manifest = page(web, &format!("{manifests}/{}.json", PLATFORM?)).await?;
    let manifest: Value = serde_json::from_str(&manifest).ok()?;
    manifest["version"].as_str().map(str::to_owned)
}

/// Its list has a line for each effort of a model.
async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = cli.run(&["models"]).await.unwrap_or_default();
    let mut models: Vec<AgentModel> = Vec::new();
    for line in listed.lines().map(str::trim) {
        let (id, name) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let is_id = id.contains('-')
            && id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-._".contains(&byte)
            });
        if !is_id {
            continue;
        }
        let known = |(_, level): &(&str, &str)| LEVELS.contains(level);
        let (id, name, level) = match id.rsplit_once('-').filter(known) {
            Some((id, level)) => {
                let name = name.trim();
                (
                    id,
                    name.rsplit_once(" (").map_or(name, |(name, _)| name),
                    Some(level),
                )
            }
            None => (id, name, None),
        };
        let level = level.map(str::to_owned);
        if let Some(model) = models.iter_mut().find(|model| model.id == id) {
            model.efforts.extend(level);
        } else if models.len() < MOST_MODELS {
            models.extend(model(
                Agent::Antigravity,
                id,
                name,
                level.into_iter().collect(),
            ));
        }
    }
    let rank = |level: &String| LEVELS.iter().position(|known| known == level);
    let mut levels = Vec::new();
    for model in &mut models {
        model.efforts.sort_by_key(rank);
        model.efforts.dedup();
        levels.extend_from_slice(&model.efforts);
    }
    levels.sort_by_key(rank);
    levels.dedup();
    AgentModels {
        efforts: levels,
        models,
    }
}

async fn plan(process: &mut Process) -> Result<Vec<UsageLimit>, String> {
    let reply = process.line().await?;
    let now = crate::identity::now_ms();
    let plan = antigravity_plan(&reply, now, now);
    Ok(plan.map_or_default(|plan| plan.reading().limits))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Group {
    models: Vec<String>,
    limits: Vec<UsageLimit>,
}

/// The plan of Antigravity CLI, which limits some of its models together.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct GroupedPlan {
    read_at_ms: u64,
    groups: Vec<Group>,
}

impl GroupedPlan {
    pub(crate) fn for_model(&self, name: &str, now_ms: u64) -> Vec<UsageLimit> {
        self.groups
            .iter()
            .find(|group| group.models.iter().any(|model| model == name))
            .into_iter()
            .flat_map(|group| &group.limits)
            .filter(|limit| limit.active_at(now_ms))
            .cloned()
            .collect()
    }

    pub(crate) fn reading(&self) -> PlanReading {
        let limits = self.groups.iter().flat_map(|group| group.limits.clone());
        PlanReading {
            agent: Agent::Antigravity,
            account: None,
            read_at_ms: self.read_at_ms,
            limits: limits.collect(),
        }
    }
}

/// One limit, unless it counts for nothing.
fn bucket(bucket: &Value, window: &str, scope: Option<String>) -> Option<UsageLimit> {
    let minutes = match window {
        "5h" => SESSION_MINUTES,
        "weekly" => WEEK_MINUTES,
        _ => return None,
    };
    let left = bucket["remaining_fraction"]
        .as_f64()
        .filter(|_| bucket["disabled"] != true)?;
    Some(UsageLimit {
        scope,
        resets_at_ms: moment(&bucket["reset_time"]),
        ..limit(Some(minutes), (1.0 - left) * 100.0, false, false)?
    })
}

pub(crate) fn antigravity_plan(
    result: &Value,
    read_at_ms: u64,
    now_ms: u64,
) -> Option<GroupedPlan> {
    let groups = result["command"]["data"]["groups"].as_array()?.iter();
    let groups = groups.map(|group| {
        let scope = scope_name(&group["name"]);
        let buckets = group["buckets"].as_array().into_iter().flatten();
        let limits = buckets
            .filter_map(|row| bucket(row, row["window"].as_str()?, scope.clone()))
            .filter(|limit| limit.active_at(now_ms));
        let described = group["description"].as_str().unwrap_or_default();
        let (_, models) = described.split_once(':').unwrap_or_default();
        let models = models.split(',').map(str::trim);
        Group {
            models: models
                .filter(|model| !model.is_empty())
                .map(str::to_owned)
                .collect(),
            limits: limits.collect(),
        }
    });
    let groups = groups
        .filter(|group| !group.limits.is_empty())
        .collect::<Vec<_>>();
    (!groups.is_empty()).then_some(GroupedPlan { read_at_ms, groups })
}

pub(crate) fn antigravity_status(status: &Value, now_ms: u64) -> Option<PlanReading> {
    let account = status["email"].as_str().filter(|email| {
        !email.is_empty()
            && email.chars().count() <= MOST_ACCOUNT_CHARS
            && !email.chars().any(char::is_control)
    })?;
    let quota = status["quota"].as_object()?.iter();
    let limits = quota.filter_map(|(id, row)| {
        let (group, window) = id.rsplit_once('-')?;
        let scope = match group {
            "gemini" => "Gemini",
            "3p" => "Claude / GPT",
            _ => group,
        };
        bucket(row, window, Some(scope_name(&scope.into())?))
    });
    let limits = limits.collect::<Vec<_>>();
    (!limits.is_empty()).then(|| PlanReading {
        agent: Agent::Antigravity,
        account: Some(account.to_owned()),
        read_at_ms: now_ms,
        limits,
    })
}

pub(crate) enum OwnTitle {
    Command(String),
    Off,
}

pub(crate) fn antigravity_title_command(home: &Path) -> Option<OwnTitle> {
    let settings = read_json(&home.join(".gemini/antigravity-cli/settings.json"))?;
    let title = &settings["title"];
    if title["enabled"] == false {
        return Some(OwnTitle::Off);
    }
    let command = title["command"].as_str()?.trim();
    (!command.is_empty()).then(|| OwnTitle::Command(command.to_owned()))
}
