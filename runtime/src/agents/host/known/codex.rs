use std::path::Path;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD_INDIFFERENT};
use serde_json::{Value, json};

use super::{Chat, Flag, Known, Mode, ModelLine, PLAIN, Package, Plan};
use crate::{
    agents::{
        Agent, AgentModels, Output, Permissions, UsageLimit,
        host::{
            CODEX_VARIABLE, CONTEXT_VARIABLE, Notes,
            accounts::read_json,
            manage::newest_release,
            models::{Cli, MOST_MODELS, every_level, model},
            server::Process,
            usage::limit,
            variable_word,
        },
    },
    provider::{codex_keeps, codex_shown},
};

const SANDBOXES: &[(&str, Permissions)] = &[
    ("read-only", Permissions::Ask),
    ("danger-full-access", Permissions::Unrestricted),
];

pub(super) static KNOWN: Known = Known {
    home: Some((".codex", "CODEX_HOME")),
    account_files: &["auth.json", "config.toml", "installation_id"],
    identity,
    install: if cfg!(windows) {
        "irm https://chatgpt.com/codex/install.ps1 | iex"
    } else {
        "curl -fsSL https://chatgpt.com/codex/install.sh | sh"
    },
    brew: Some("codex"),
    package: Some(Package {
        name: |_| ("@openai/codex", "latest"),
        needs_script: false,
    }),
    newest: |web, _| Box::pin(newest_release(web, "openai/codex")),
    model_flag: "-m",
    effort_flag: Some(("-c", "model_reasoning_effort=")),
    permissions: Mode {
        starts: &[
            (Permissions::Ask, &["-a", "on-request", "-s", "read-only"]),
            (Permissions::Auto, &["--approve-for-me"]),
            (
                Permissions::Unrestricted,
                &["--dangerously-bypass-approvals-and-sandbox"],
            ),
        ],
        lines: &[
            (
                Permissions::Ask,
                "/permissions :read-only --approval-policy=on-request --reviewer=user",
            ),
            (
                Permissions::Auto,
                "/permissions :workspace --approval-policy=on-request --reviewer=auto_review",
            ),
        ],
        flags: &[
            Flag::Alone(
                "--dangerously-bypass-approvals-and-sandbox",
                Some(Permissions::Unrestricted),
            ),
            Flag::Alone("--yolo", Some(Permissions::Unrestricted)),
            Flag::Alone("--approve-for-me", Some(Permissions::Auto)),
            Flag::Word("-s", "", SANDBOXES),
            Flag::Word("--sandbox", "", SANDBOXES),
            Flag::Word("-a", "", &[]),
            Flag::Word("--ask-for-approval", "", &[]),
        ],
        ..Mode::NONE
    },
    output: Mode {
        starts: &[
            (
                Output::Quiet,
                &[
                    "-c",
                    "hide_agent_reasoning=true",
                    "-c",
                    "show_raw_agent_reasoning=false",
                    "-c",
                    "model_reasoning_summary=none",
                    "-c",
                    "tui.auto_recap=false",
                    "-c",
                    "tui.show_tooltips=false",
                    "-c",
                    "tui.animations=false",
                    "-c",
                    "tui.status_line=[]",
                ],
            ),
            (Output::Standard, &[]),
            (
                Output::Detailed,
                &[
                    "-c",
                    "hide_agent_reasoning=false",
                    "-c",
                    "model_reasoning_summary=detailed",
                ],
            ),
        ],
        flags: &[
            Flag::Word("-c", "hide_agent_reasoning=", &[("true", Output::Quiet)]),
            Flag::Word("-c", "show_raw_agent_reasoning=", &[]),
            Flag::Word(
                "-c",
                "model_reasoning_summary=",
                &[("detailed", Output::Detailed)],
            ),
            Flag::Word("-c", "tui.auto_recap=", &[]),
            Flag::Word("-c", "tui.show_tooltips=", &[]),
            Flag::Word("-c", "tui.animations=", &[]),
            Flag::Word("-c", "tui.status_line=", &[]),
        ],
        usual: Some(Output::Standard),
        ..Mode::NONE
    },
    fast: Mode {
        starts: &[
            (true, &["-c", "service_tier=priority"]),
            (false, &["-c", "service_tier=default"]),
        ],
        lines: &[
            (true, "/model --speed=fast"),
            (false, "/model --speed=standard"),
        ],
        flags: &[Flag::Word(
            "-c",
            "service_tier=",
            &[
                ("fast", true),
                ("priority", true),
                ("default", false),
                ("standard", false),
            ],
        )],
        ..Mode::NONE
    },
    model_line: Some(ModelLine::Together("--reasoning=", "")),
    resume: Some("resume"),
    questions: &["Implement this plan?"],
    // By its own list of 0.180.0. Its server does not tell of them.
    terminal_commands: "agents app approve archive cd clear config copy daemon daybreak delete diff exit \
        experimental export feedback fork hooks ide import init keymap logout mcp memories \
        mention new persistent pets plugins presets ps pwd raw rc recap resume side status \
        statusline stop subagents theme title tui vim voice warnings",
    changes_any_time: true,
    lists_conversations: true,
    shown: codex_shown,
    keeps: codex_keeps,
    keeps_permissions: |notes| notes.codex_servers.is_some(),
    chat: Chat::Linked,
    model_named: |name| Some(name),
    noted,
    lacks_note,
    models: |cli| Box::pin(models(cli)),
    plan: Some(Plan {
        arguments: &["app-server"],
        is_asked: true,
        read: |process| Box::pin(plan(process)),
    }),
    ..PLAIN
};

fn identity(_: &Path, folder: &Path) -> Option<String> {
    let account = read_json(&folder.join("auth.json"))?;
    let token = account["tokens"]["id_token"].as_str()?;
    let claims = URL_SAFE_NO_PAD_INDIFFERENT
        .decode(token.split('.').nth(1)?)
        .ok()?;
    let claims: Value = serde_json::from_slice(&claims).ok()?;
    claims["email"].as_str().map(str::to_owned)
}

fn noted(command: &str, notes: &Notes) -> Option<String> {
    Some(if notes.codex_servers.is_some() {
        let server = variable_word(&notes.shell, "", CODEX_VARIABLE);
        format!("{command} --remote {server}")
    } else {
        let note = variable_word(&notes.shell, "developer_instructions=", CONTEXT_VARIABLE);
        format!("{command} --no-daemon -c {note}")
    })
}

fn lacks_note(arguments: &[String], _: Option<&str>, notes: &Notes) -> bool {
    let on_server = |address: &str| {
        notes
            .codex_servers
            .as_deref()
            .is_some_and(|start| address.starts_with(start))
    };
    let mut remote = false;
    !arguments.iter().any(|argument| {
        let address = if std::mem::replace(&mut remote, argument == "--remote") {
            Some(argument.as_str())
        } else {
            argument.strip_prefix("--remote=")
        };
        address.is_some_and(on_server)
            || argument.starts_with("developer_instructions=") && argument.contains("Kodosi")
    })
}

async fn models(cli: &Cli<'_>) -> AgentModels {
    let listed = cli.run(&["debug", "models"]).await.unwrap_or_default();
    let listed: Value = serde_json::from_str(&listed).unwrap_or_default();
    let entries = listed["models"].as_array().into_iter().flatten();
    let mut entries = entries
        .filter(|entry| matches!(entry["visibility"].as_str(), None | Some("list")))
        .collect::<Vec<_>>();
    entries.sort_by_key(|entry| entry["priority"].as_i64().unwrap_or(i64::MAX));
    let models = entries.into_iter().take(MOST_MODELS).filter_map(|entry| {
        let id = entry["slug"].as_str()?;
        let levels = entry["supported_reasoning_levels"].as_array();
        let levels = levels.into_iter().flatten();
        let levels = levels.filter_map(|level| level.get("effort").unwrap_or(level).as_str());
        let name = entry["display_name"].as_str().unwrap_or(id);
        model(Agent::Codex, id, name, levels.map(str::to_owned).collect())
    });
    let models = models.collect::<Vec<_>>();
    AgentModels {
        efforts: every_level(&models),
        models,
    }
}

async fn plan(process: &mut Process) -> Result<Vec<UsageLimit>, String> {
    let client = json!({"name": "kodosi", "title": "Kodosi", "version": env!("CARGO_PKG_VERSION")});
    let hello = json!({"method": "initialize", "id": 0, "params": {"clientInfo": client}});
    process.send_line(&hello).await?;
    process.line_answer(0).await?;
    process.send_line(&json!({"method": "initialized"})).await?;
    process
        .send_line(&json!({"method": "account/rateLimits/read", "id": 1}))
        .await?;
    Ok(codex_limits(&process.line_answer(1).await?))
}

pub(crate) fn codex_limits(result: &Value) -> Vec<UsageLimit> {
    let snapshot = result
        .pointer("/rateLimitsByLimitId/codex")
        .unwrap_or(&result["rateLimits"]);
    ["primary", "secondary"]
        .into_iter()
        .filter_map(|window| {
            let window = &snapshot[window];
            let minutes = window["windowDurationMins"].as_u64()?;
            let resets_at = window["resetsAt"].as_u64();
            Some(UsageLimit {
                resets_at_ms: resets_at.and_then(|seconds| seconds.checked_mul(1000)),
                ..limit(
                    Some(u32::try_from(minutes).ok()?),
                    None,
                    window["usedPercent"].as_f64()?,
                    false,
                    false,
                )?
            })
        })
        .collect()
}

pub(crate) fn codex_instructions(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = "developer_instructions=\"".to_owned();
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            control if control.is_control() => {
                let _ = write!(out, "\\u{:04X}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
    out
}
