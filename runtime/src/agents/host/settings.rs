use super::{Agent, AgentSettings, Output, Permissions, last_value, live::is_value};
use crate::terminal::TerminalFace;

pub(crate) const NO_RUNNING_AGENT: &str = "No agent runs in front in this session.";
const CLAUDE_QUESTIONS: [&str; 2] = ["Switch model?", "Change effort level?"];

pub(crate) fn asks(questions: &[&str], screen: &str) -> bool {
    screen.lines().any(|line| questions.contains(&line.trim()))
}

impl Agent {
    pub(crate) const fn screen_questions(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &CLAUDE_QUESTIONS,
            Self::Codex | Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => &[],
        }
    }

    const fn fast_line(self, fast: bool) -> Option<&'static str> {
        match (self, fast) {
            (Self::Claude, true) => Some("/fast on"),
            (Self::Claude, false) => Some("/fast off"),
            (Self::Codex, true) => Some("/model --speed=fast"),
            (Self::Codex, false) => Some("/model --speed=standard"),
            (Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity, _) => None,
        }
    }

    pub(crate) fn types(self, part: &AgentSettings) -> bool {
        self != Self::Copilot || (part.effort.is_none() && part.context.is_none())
    }

    pub(crate) fn live_lines(
        self,
        change: &AgentSettings,
        face: Option<TerminalFace>,
        running: Option<Permissions>,
    ) -> Result<Vec<(String, AgentSettings)>, String> {
        let label = self.label();
        let can = self.live_in(face, running);
        let could = self.live_in(Some(TerminalFace::Chat), running);
        if change.is_empty() {
            return Err("Choose what to change.".to_owned());
        }
        if !change.is_valid() {
            return Err(format!(
                "{label} has no such model, effort or context window."
            ));
        }
        let unchanged = |what: &str| {
            format!(
                "{label} can't change its {what} while it runs. Choose it when you start {label}."
            )
        };
        let refused = |what: &str, chat_can: bool| {
            if chat_can {
                format!(
                    "{label} changes its {what} only through its chat, which isn't connected now."
                )
            } else {
                unchanged(what)
            }
        };
        if change.model.is_some() && !can.model {
            return Err(unchanged("model"));
        }
        if change.effort.is_some() && !can.effort {
            return Err(refused("effort", could.effort));
        }
        if change.context.is_some() && self.context_flag().is_none() {
            return Err(format!("{label} has no context window to choose."));
        }
        if change.context.is_some() && !can.context {
            return Err(refused("context window", could.context));
        }
        if change.fast.is_some() && !can.fast {
            return Err(format!("{label} has no fast mode."));
        }
        if change
            .permissions
            .is_some_and(|permissions| !can.permissions.contains(&permissions))
        {
            return Err(unchanged("permissions"));
        }
        if change.output.is_some() {
            return Err(unchanged("output"));
        }
        let part = |model: Option<&String>, effort: Option<&String>| AgentSettings {
            model: model.cloned(),
            effort: effort.cloned(),
            ..AgentSettings::default()
        };
        let mut lines = Vec::new();
        match (self, &change.model, &change.effort) {
            (Self::Codex, model, effort) if model.is_some() || effort.is_some() => {
                let line = [
                    Some("/model".to_owned()),
                    model.clone(),
                    effort
                        .as_ref()
                        .map(|effort| format!("--reasoning={effort}")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                lines.push((line, part(model.as_ref(), effort.as_ref())));
            }
            (Self::Copilot, model, effort)
                if model.is_some() || effort.is_some() || change.context.is_some() =>
            {
                let line = [
                    Some("/model".to_owned()),
                    model.clone(),
                    effort.as_ref().map(|effort| format!("--effort={effort}")),
                    change
                        .context
                        .as_ref()
                        .map(|context| format!("--context={context}")),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
                lines.push((
                    line,
                    AgentSettings {
                        context: change.context.clone(),
                        ..part(model.as_ref(), effort.as_ref())
                    },
                ));
            }
            (Self::Claude | Self::Antigravity, model, effort) => {
                if let Some(model) = model {
                    lines.push((format!("/model {model}"), part(Some(model), None)));
                }
                if let Some(effort) = effort {
                    lines.push((format!("/effort {effort}"), part(None, Some(effort))));
                }
            }
            _ => {}
        }
        if let Some(fast) = change.fast {
            let line = self.fast_line(fast).ok_or_else(|| unchanged("fast mode"))?;
            lines.push((
                line.to_owned(),
                AgentSettings {
                    fast: Some(fast),
                    ..AgentSettings::default()
                },
            ));
        }
        if let Some(permissions) = change.permissions {
            let line = match (self, permissions) {
                (Self::Codex, Permissions::Ask) => {
                    "/permissions :read-only --approval-policy=on-request --reviewer=user"
                }
                (Self::Codex, Permissions::Auto) => {
                    "/permissions :workspace --approval-policy=on-request --reviewer=auto_review"
                }
                (Self::Copilot, Permissions::Ask) => "/permissions default",
                (Self::Copilot, Permissions::Auto) => "/permissions assisted",
                (Self::Copilot, Permissions::Unrestricted) => "/permissions allow-all",
                (Self::Cursor, Permissions::Ask) => "/run-everything off",
                (Self::Cursor, Permissions::Unrestricted) => "/run-everything on",
                (Self::Antigravity, Permissions::Ask) => "/mode default",
                (Self::Antigravity, Permissions::Auto) => "/mode auto",
                _ => return Err(unchanged("permissions")),
            };
            lines.push((
                line.to_owned(),
                AgentSettings {
                    permissions: Some(permissions),
                    ..AgentSettings::default()
                },
            ));
        }
        Ok(lines)
    }

    pub(crate) fn started_with(self, arguments: &[String]) -> AgentSettings {
        if arguments.is_empty() {
            return AgentSettings::default();
        }
        let value = |flag: &str| last_value(arguments, flag, "");
        let model = last_value(arguments, self.model_flag(), "")
            .filter(|model| is_value(model))
            .map(str::to_owned);
        let effort = self.effort_flag().and_then(|(flag, start)| {
            last_value(arguments, flag, start)
                .and_then(|value| value.strip_prefix(start))
                .filter(|effort| is_value(effort))
                .map(str::to_owned)
        });
        let context = self.context_flag().and_then(|flag| {
            last_value(arguments, flag, "")
                .filter(|context| is_value(context))
                .map(str::to_owned)
        });
        let fast = match self {
            Self::Claude => match value("--fast-mode") {
                Some("on") => Some(true),
                Some("off") => Some(false),
                _ => None,
            },
            Self::Codex => match last_value(arguments, "-c", "service_tier=")
                .and_then(|value| value.strip_prefix("service_tier="))
                .map(|tier| tier.trim_matches('"'))
            {
                Some("fast" | "priority") => Some(true),
                Some("default" | "standard") => Some(false),
                _ => None,
            },
            Self::Copilot | Self::Cursor | Self::Opencode | Self::Antigravity => None,
        };
        AgentSettings {
            model,
            effort,
            context,
            permissions: self.started_permissions(arguments),
            output: self.started_output(arguments),
            fast,
        }
    }

    fn started_permissions(self, arguments: &[String]) -> Option<Permissions> {
        let has = |flags: &[&str]| has_any(arguments, flags);
        let value = |flag: &str| last_value(arguments, flag, "");
        match self {
            Self::Claude | Self::Antigravity if has(&["--dangerously-skip-permissions"]) => {
                Some(Permissions::Unrestricted)
            }
            Self::Claude => match value("--permission-mode") {
                Some("manual" | "default") => Some(Permissions::Ask),
                Some("auto") => Some(Permissions::Auto),
                Some("bypassPermissions") => Some(Permissions::Unrestricted),
                _ => None,
            },
            Self::Codex if has(&["--dangerously-bypass-approvals-and-sandbox", "--yolo"]) => {
                Some(Permissions::Unrestricted)
            }
            Self::Codex if has(&["--approve-for-me"]) => Some(Permissions::Auto),
            Self::Codex => match value("-s").or_else(|| value("--sandbox")) {
                Some("read-only") => Some(Permissions::Ask),
                Some("danger-full-access") => Some(Permissions::Unrestricted),
                _ => None,
            },
            Self::Copilot if has(&["--yolo", "--allow-all"]) => Some(Permissions::Unrestricted),
            Self::Cursor if has(&["--force", "-f", "--yolo"]) => Some(Permissions::Unrestricted),
            Self::Antigravity => match value("--mode") {
                Some("auto") => Some(Permissions::Auto),
                Some("") if runs_acp(arguments) => Some(Permissions::Ask),
                Some(_) => None,
                None => match antigravity_setting(arguments, "agentMode").as_deref() {
                    Some("") => Some(Permissions::Ask),
                    Some("auto") => Some(Permissions::Auto),
                    _ => None,
                },
            },
            Self::Opencode if has(&["--auto"]) => Some(Permissions::Auto),
            Self::Opencode if has(&["--yolo", "--dangerously-skip-permissions"]) => None,
            Self::Copilot | Self::Cursor | Self::Opencode => Some(Permissions::Ask),
        }
    }

    fn started_output(self, arguments: &[String]) -> Option<Output> {
        match self {
            Self::Claude => match last_value(arguments, "--settings", r#"{"viewMode""#) {
                Some(settings) if settings.contains(r#""focus""#) => Some(Output::Quiet),
                Some(settings) if settings.contains(r#""verbose""#) => Some(Output::Detailed),
                _ if has_any(arguments, &["--verbose"]) => Some(Output::Detailed),
                _ => Some(Output::Standard),
            },
            Self::Codex => {
                if last_value(arguments, "-c", "hide_agent_reasoning=true").is_some() {
                    Some(Output::Quiet)
                } else if last_value(arguments, "-c", "model_reasoning_summary=detailed").is_some()
                {
                    Some(Output::Detailed)
                } else {
                    Some(Output::Standard)
                }
            }
            Self::Antigravity => match antigravity_setting(arguments, "verbosity").as_deref() {
                Some("low") => Some(Output::Quiet),
                Some("high") => Some(Output::Detailed),
                _ => Some(Output::Standard),
            },
            Self::Copilot | Self::Cursor | Self::Opencode => None,
        }
    }
}

fn runs_acp(arguments: &[String]) -> bool {
    matches!(arguments, [program, action, ..]
        if action == "acp" && std::path::Path::new(program).file_name().is_some_and(|name| name == "kodosi"))
}

fn antigravity_setting(arguments: &[String], name: &str) -> Option<String> {
    let settings = last_value(arguments, "--settings", "{")?;
    let settings = serde_json::from_str::<serde_json::Value>(settings).ok()?;
    settings.get(name)?.as_str().map(str::to_owned)
}

fn has_any(arguments: &[String], flags: &[&str]) -> bool {
    arguments
        .iter()
        .skip(1)
        .any(|argument| flags.contains(&argument.as_str()))
}
