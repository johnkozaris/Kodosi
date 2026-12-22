use std::path::Path;

use super::{
    Agent, AgentSettings, CONTEXT_VARIABLE, Notes, OPENCODE_CONFIG, Output, Permissions,
    as_shell_word, copilot_arguments, cursor_plugin, models, opencode_config, shell_word,
    variable_word,
};

const CLAUDE_QUIET: &str = r#"{"viewMode":"focus","tui":"fullscreen","showThinkingSummaries":false,"spinnerTipsEnabled":false,"showTurnDuration":false,"prefersReducedMotion":true,"feedbackSurveyRate":0,"promptSuggestionEnabled":false}"#;
const CLAUDE_DETAILED: &str = r#"{"viewMode":"verbose","showThinkingSummaries":true}"#;
const ANTIGRAVITY_ASK: &str = r#"{"agentMode":""}"#;
const ANTIGRAVITY_QUIET: &str =
    r#"{"verbosity":"low","showTips":false,"showFeedbackSurvey":false}"#;
const ANTIGRAVITY_DETAILED: &str = r#"{"verbosity":"high","showThinking":true}"#;
pub(super) const ANTIGRAVITY_TITLE: &str =
    r#"{"title":{"command":"kodosi internal-title","type":"command"}}"#;

impl Agent {
    pub(crate) const fn prompt_flag(self) -> Option<&'static str> {
        match self {
            Self::Copilot | Self::Antigravity => Some("-i"),
            Self::Opencode => Some("--prompt"),
            Self::Claude | Self::Codex | Self::Cursor => None,
        }
    }

    pub(crate) const fn model_flag(self) -> &'static str {
        match self {
            Self::Codex => "-m",
            Self::Claude | Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => {
                "--model"
            }
        }
    }

    pub(crate) const fn effort_flag(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Claude | Self::Antigravity => Some(("--effort", "")),
            Self::Codex => Some(("-c", "model_reasoning_effort=")),
            Self::Copilot => Some(("--reasoning-effort", "")),
            Self::Cursor | Self::Opencode => None,
        }
    }

    pub(crate) const fn context_flag(self) -> Option<&'static str> {
        match self {
            Self::Copilot => Some("--context"),
            Self::Claude | Self::Codex | Self::Cursor | Self::Opencode | Self::Antigravity => None,
        }
    }

    pub(crate) fn running(self, model: &str, context: Option<&str>) -> Option<AgentSettings> {
        let model = match self {
            Self::Claude => models::claude_alias(model)?,
            Self::Copilot | Self::Codex => model,
            Self::Cursor | Self::Opencode | Self::Antigravity => return None,
        };
        Some(AgentSettings {
            model: Some(model.to_owned()),
            context: context.map(str::to_owned),
            ..AgentSettings::default()
        })
        .filter(AgentSettings::is_valid)
    }

    pub(crate) const fn name_flag(self) -> Option<&'static str> {
        match self {
            Self::Claude | Self::Copilot => Some("--name"),
            Self::Codex | Self::Cursor | Self::Opencode | Self::Antigravity => None,
        }
    }

    pub(crate) fn conversation_name(self, name: &str) -> Option<&str> {
        let name = name.trim();
        (self.name_flag().is_some()
            && !name.is_empty()
            && name.chars().count() <= 100
            && !name.contains(char::is_control)
            && !(self == Self::Copilot && name.contains('"')))
        .then_some(name)
    }

    pub(crate) fn rename_line(self, name: &str) -> Option<String> {
        self.conversation_name(name)
            .map(|name| format!("/rename {name}"))
    }

    pub(crate) const fn permission_words(
        self,
        permissions: Permissions,
    ) -> Option<&'static [&'static str]> {
        match (self, permissions) {
            (Self::Claude, Permissions::Ask) => Some(&["--permission-mode", "manual"]),
            (Self::Claude, Permissions::Auto) => Some(&["--permission-mode", "auto"]),
            (Self::Claude, Permissions::Unrestricted) => Some(&["--dangerously-skip-permissions"]),
            (Self::Codex, Permissions::Ask) => Some(&["-a", "on-request", "-s", "read-only"]),
            (Self::Codex, Permissions::Auto) => Some(&["--approve-for-me"]),
            (Self::Codex, Permissions::Unrestricted) => {
                Some(&["--dangerously-bypass-approvals-and-sandbox"])
            }
            (Self::Copilot | Self::Cursor | Self::Opencode, Permissions::Ask) => Some(&[]),
            (Self::Copilot, Permissions::Unrestricted) => Some(&["--yolo"]),
            (Self::Cursor, Permissions::Unrestricted) => Some(&["--force"]),
            (Self::Opencode, Permissions::Auto) => Some(&["--auto"]),
            (Self::Antigravity, Permissions::Ask) => Some(&["--settings", ANTIGRAVITY_ASK]),
            (Self::Antigravity, Permissions::Auto) => Some(&["--mode", "auto"]),
            (Self::Antigravity, Permissions::Unrestricted) => {
                Some(&["--dangerously-skip-permissions"])
            }
            (Self::Copilot | Self::Cursor, Permissions::Auto)
            | (Self::Opencode, Permissions::Unrestricted) => None,
        }
    }

    pub(crate) const fn output_words(self, output: Output) -> Option<&'static [&'static str]> {
        match (self, output) {
            (_, Output::Standard) | (Self::Copilot, Output::Quiet) => Some(&[]),
            (Self::Claude, Output::Quiet) => Some(&["--settings", CLAUDE_QUIET]),
            (Self::Claude, Output::Detailed) => Some(&["--settings", CLAUDE_DETAILED]),
            (Self::Codex, Output::Quiet) => Some(&[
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
            ]),
            (Self::Codex, Output::Detailed) => Some(&[
                "-c",
                "hide_agent_reasoning=false",
                "-c",
                "model_reasoning_summary=detailed",
            ]),
            (Self::Antigravity, Output::Quiet) => Some(&["--settings", ANTIGRAVITY_QUIET]),
            (Self::Antigravity, Output::Detailed) => Some(&["--settings", ANTIGRAVITY_DETAILED]),
            (Self::Copilot, Output::Detailed) | (Self::Cursor | Self::Opencode, _) => None,
        }
    }

    pub(crate) const fn fast_words(self, fast: bool) -> Option<&'static [&'static str]> {
        match (self, fast) {
            (Self::Claude, true) => Some(&["--fast-mode", "on"]),
            (Self::Claude, false) => Some(&["--fast-mode", "off"]),
            (Self::Codex, true) => Some(&["-c", "service_tier=priority"]),
            (Self::Codex, false) => Some(&["-c", "service_tier=default"]),
            (Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity, _) => None,
        }
    }

    pub(crate) const fn runs_in_chat(self) -> bool {
        cfg!(unix) && matches!(self, Self::Antigravity)
    }

    pub(crate) const fn has_chat(self) -> bool {
        matches!(self, Self::Claude | Self::Codex | Self::Copilot) || self.runs_in_chat()
    }

    pub(crate) const fn has_fast(self) -> bool {
        self.fast_words(true).is_some()
    }

    pub(crate) fn permissions(self) -> Vec<Permissions> {
        Permissions::ALL
            .into_iter()
            .filter(|permissions| self.permission_words(*permissions).is_some())
            .collect()
    }

    pub(crate) fn default_permissions(self) -> Permissions {
        if self == Self::Antigravity {
            Permissions::Auto
        } else if self.permission_words(Permissions::Unrestricted).is_some() {
            Permissions::Unrestricted
        } else {
            Permissions::Ask
        }
    }

    pub(crate) fn default_output(self) -> Output {
        if self.output_words(Output::Quiet).is_some() {
            Output::Quiet
        } else {
            Output::Standard
        }
    }

    pub(crate) fn outputs(self) -> Vec<Output> {
        let outputs: Vec<_> = Output::ALL
            .into_iter()
            .filter(|output| self.output_words(*output).is_some())
            .collect();
        if outputs.len() > 1 {
            outputs
        } else {
            Vec::new()
        }
    }

    const fn mode_flags(self) -> &'static [(&'static str, Option<&'static str>, Setting)] {
        use Setting::{Fast, Output, Permissions};
        match self {
            Self::Claude => &[
                ("--permission-mode", Some(""), Permissions),
                ("--dangerously-skip-permissions", None, Permissions),
                ("--allow-dangerously-skip-permissions", None, Permissions),
                ("--settings", Some(r#"{"viewMode""#), Output),
                ("--verbose", None, Output),
                ("--fast-mode", Some(""), Fast),
            ],
            Self::Codex => &[
                ("-a", Some(""), Permissions),
                ("--ask-for-approval", Some(""), Permissions),
                ("-s", Some(""), Permissions),
                ("--sandbox", Some(""), Permissions),
                (
                    "--dangerously-bypass-approvals-and-sandbox",
                    None,
                    Permissions,
                ),
                ("--yolo", None, Permissions),
                ("--approve-for-me", None, Permissions),
                ("-c", Some("hide_agent_reasoning="), Output),
                ("-c", Some("show_raw_agent_reasoning="), Output),
                ("-c", Some("model_reasoning_summary="), Output),
                ("-c", Some("tui.auto_recap="), Output),
                ("-c", Some("tui.show_tooltips="), Output),
                ("-c", Some("tui.animations="), Output),
                ("-c", Some("tui.status_line="), Output),
                ("-c", Some("service_tier="), Fast),
            ],
            Self::Copilot => &[
                ("--yolo", None, Permissions),
                ("--allow-all", None, Permissions),
                ("--allow-all-tools", None, Permissions),
                ("--allow-all-paths", None, Permissions),
                ("--allow-all-urls", None, Permissions),
            ],
            Self::Cursor => &[
                ("--force", None, Permissions),
                ("-f", None, Permissions),
                ("--yolo", None, Permissions),
            ],
            Self::Opencode => &[
                ("--auto", None, Permissions),
                ("--yolo", None, Permissions),
                ("--dangerously-skip-permissions", None, Permissions),
            ],
            Self::Antigravity => &[
                ("--mode", Some(""), Permissions),
                ("--dangerously-skip-permissions", None, Permissions),
                ("--sandbox", None, Permissions),
                ("--settings", Some("{"), Output),
            ],
        }
    }

    pub(crate) fn chosen(
        self,
        arguments: &[String],
        changed: &AgentSettings,
        permissions: bool,
    ) -> Vec<String> {
        let model = changed.model.clone();
        let effort = self
            .effort_flag()
            .and_then(|(_, start)| Some(format!("{start}{}", changed.effort.as_deref()?)));
        let effort_flag = self
            .effort_flag()
            .filter(|_| changed.model.is_none() || changed.effort.is_some());
        let context_flag = self
            .context_flag()
            .filter(|_| changed.model.is_none() || changed.context.is_some());
        let mut words: Vec<_> = [
            Some((self.model_flag(), "", model)),
            effort_flag.map(|(flag, start)| (flag, start, effort)),
            context_flag.map(|flag| (flag, "", changed.context.clone())),
        ]
        .into_iter()
        .flatten()
        .filter_map(|(flag, start, now)| {
            let value = now.or_else(|| last_value(arguments, flag, start).map(str::to_owned))?;
            Some(format!("{flag} {}", shell_word(&value)?))
        })
        .collect();
        for (flag, start, setting) in self.mode_flags() {
            let replaced = match setting {
                Setting::Permissions => !permissions || changed.permissions.is_some(),
                Setting::Output => changed.output.is_some(),
                Setting::Fast => changed.fast.is_some(),
            };
            if replaced {
                continue;
            }
            let word = start.map_or_else(
                || {
                    arguments
                        .iter()
                        .skip(1)
                        .any(|argument| argument == flag)
                        .then(|| (*flag).to_owned())
                },
                |start| {
                    last_value(arguments, flag, start)
                        .and_then(shell_word)
                        .map(|value| format!("{flag} {value}"))
                },
            );
            words.extend(word);
        }
        let now = [
            changed
                .permissions
                .filter(|_| permissions)
                .and_then(|permissions| self.permission_words(permissions)),
            changed.output.and_then(|output| self.output_words(output)),
            changed.fast.and_then(|fast| self.fast_words(fast)),
        ];
        words.extend(
            now.into_iter()
                .flatten()
                .flatten()
                .filter_map(|word| shell_word(word)),
        );
        words
    }

    pub(crate) fn with_context(self, command: &str, notes: &Notes) -> String {
        let shell = &notes.shell;
        let words = match self {
            Self::Codex if notes.codex_servers.is_some() => Some(format!(
                "{command} --remote {}",
                variable_word(shell, "", crate::chat::CODEX_VARIABLE)
            )),
            Self::Codex => Some(format!(
                "{command} --no-daemon -c {}",
                variable_word(shell, "developer_instructions=", CONTEXT_VARIABLE)
            )),
            Self::Cursor if notes.installed.cursor_plugins => cursor_plugin(&notes.folder)
                .map(|plugin| format!("{command} --plugin-dir {}", as_shell_word(shell, &plugin))),
            Self::Copilot => copilot_arguments(&notes.folder).map(|[option, plugin, mode]| {
                format!(
                    "{command} {option} {} {mode}",
                    as_shell_word(shell, &plugin)
                )
            }),
            Self::Opencode if !cfg!(windows) => {
                let standalone = match notes.installed.opencode_version {
                    Some(version) if version >= 2 => " --standalone",
                    Some(_) => "",
                    None => return command.to_owned(),
                };
                opencode_config(&notes.folder).map(|config| {
                    let config = as_shell_word(shell, &format!("{OPENCODE_CONFIG}={config}"));
                    format!("env {config} {command}{standalone}")
                })
            }
            Self::Claude | Self::Cursor | Self::Opencode | Self::Antigravity => None,
        };
        words.unwrap_or_else(|| command.to_owned())
    }

    pub(crate) const fn shown_variable(self) -> &'static str {
        match self.home() {
            Some((_, variable)) => variable,
            None if matches!(self, Self::Opencode) => OPENCODE_CONFIG,
            None => CONTEXT_VARIABLE,
        }
    }

    pub(crate) fn started_without_note(
        self,
        arguments: &[String],
        variable: Option<&str>,
        notes: &Notes,
    ) -> bool {
        let has_note = match self {
            Self::Codex => {
                let kodosi_server = |address: &str| {
                    notes
                        .codex_servers
                        .as_deref()
                        .is_some_and(|start| address.starts_with(start))
                };
                let in_line = arguments.iter().any(|argument| {
                    argument.starts_with("developer_instructions=") && argument.contains("Kodosi")
                });
                let on_server = arguments.iter().any(|argument| {
                    argument
                        .strip_prefix("--remote=")
                        .is_some_and(kodosi_server)
                }) || arguments
                    .windows(2)
                    .any(|pair| pair[0] == "--remote" && kodosi_server(&pair[1]));
                in_line || on_server
            }
            Self::Cursor if notes.installed.cursor_plugins => cursor_plugin(&notes.folder)
                .is_none_or(|plugin| {
                    arguments
                        .windows(2)
                        .any(|pair| pair[0] == "--plugin-dir" && pair[1] == plugin)
                }),
            Self::Opencode if notes.installed.opencode_version.is_some() => {
                opencode_config(&notes.folder)
                    .is_none_or(|config| variable == Some(config.as_str()))
            }
            Self::Claude | Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => {
                true
            }
        };
        !has_note && !arguments.is_empty()
    }

    pub(crate) const fn home(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Claude => Some((".claude", "CLAUDE_CONFIG_DIR")),
            Self::Codex => Some((".codex", "CODEX_HOME")),
            Self::Copilot => Some((".copilot", "COPILOT_HOME")),
            Self::Cursor | Self::Opencode | Self::Antigravity => None,
        }
    }

    pub(crate) fn account_folder(
        self,
        home: &Path,
        variable: Option<String>,
    ) -> Option<std::path::PathBuf> {
        let (usual, _) = self.home()?;
        Some(
            variable
                .map(std::path::PathBuf::from)
                .filter(|folder| folder.is_absolute())
                .map_or_else(|| home.join(usual), |folder| folder.components().collect()),
        )
    }
}

pub(crate) fn codex_instructions(text: &str) -> String {
    use std::fmt::Write as _;

    const PREFIX: &str = "developer_instructions=\"";
    let mut out = String::with_capacity(PREFIX.len() + text.len() + 1);
    out.push_str(PREFIX);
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

/// Antigravity CLI takes only its last `--settings`.
pub(super) fn one_settings(words: Vec<String>) -> Vec<String> {
    if words.iter().filter(|word| *word == "--settings").count() < 2 {
        return words;
    }
    let mut merged = serde_json::Map::new();
    let mut kept = Vec::with_capacity(words.len());
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        if word == "--settings"
            && let Some(value) = words.next()
        {
            match serde_json::from_str(&value) {
                Ok(serde_json::Value::Object(settings)) => merged.extend(settings),
                _ => kept.extend([word, value]),
            }
        } else {
            kept.push(word);
        }
    }
    if !merged.is_empty() {
        kept.push("--settings".to_owned());
        kept.push(serde_json::Value::Object(merged).to_string());
    }
    kept
}

enum Setting {
    Permissions,
    Output,
    Fast,
}

pub(super) fn last_value<'a>(arguments: &'a [String], flag: &str, start: &str) -> Option<&'a str> {
    let mut found = None;
    let mut rest = arguments.iter().skip(1);
    while let Some(argument) = rest.next() {
        let value = if argument == flag {
            rest.next().map(String::as_str)
        } else {
            argument
                .strip_prefix(flag)
                .and_then(|value| value.strip_prefix('='))
        };
        if let Some(value) = value.filter(|value| value.starts_with(start)) {
            found = Some(value);
        }
    }
    found
}
