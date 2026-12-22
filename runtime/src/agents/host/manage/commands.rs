//! The commands that install an agent or bring it up to date.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InstallRoute {
    Native,
    HomebrewCask,
    HomebrewFormula,
    Npm,
    Pnpm,
    Bun,
    Winget,
}

pub(super) fn detect_route(executable: &Path) -> InstallRoute {
    let canonical = std::fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
    let lowered = canonical
        .to_string_lossy()
        .replace('\\', "/")
        .to_ascii_lowercase();
    if lowered.contains("/caskroom/") {
        return InstallRoute::HomebrewCask;
    }
    if lowered.contains("/cellar/") || lowered.contains("/linuxbrew/") {
        return InstallRoute::HomebrewFormula;
    }
    if lowered.contains("/.pnpm/") || lowered.contains("/pnpm/") {
        return InstallRoute::Pnpm;
    }
    if lowered.contains("/.bun/") {
        return InstallRoute::Bun;
    }
    if lowered.contains("/node_modules/")
        || lowered.contains("/.npm-global/")
        || lowered.contains("/appdata/roaming/npm/")
        || (matches!(
            canonical
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("cmd" | "ps1")
        ) && canonical
            .parent()
            .is_some_and(|dir| dir.join("node_modules").is_dir()))
    {
        return InstallRoute::Npm;
    }
    if lowered.contains("/winget/") {
        return InstallRoute::Winget;
    }
    InstallRoute::Native
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CommandSpec {
    pub(super) program: OsString,
    pub(super) args: Vec<OsString>,
    pub(super) env: Vec<(&'static str, String)>,
    pub(super) typed: String,
    pub(super) setup: Option<(InstallRoute, &'static str)>,
}

impl CommandSpec {
    fn new(name: &str, program: impl Into<OsString>, args: &[&str]) -> Self {
        Self {
            program: program.into(),
            args: args.iter().map(OsString::from).collect(),
            env: Vec::new(),
            setup: None,
            typed: std::iter::once(name)
                .chain(args.iter().copied())
                .collect::<Vec<_>>()
                .join(" "),
        }
    }

    fn typed_as(mut self, typed: &str) -> Self {
        typed.clone_into(&mut self.typed);
        self
    }

    pub(super) async fn prepare(&mut self, facts: &Facts, agent: Agent) -> Result<(), Text> {
        if let Some((route, name)) = self.setup
            && let Some(option) =
                setup::option(route, Path::new(&self.program), name, facts, agent).await?
        {
            self.typed.push(' ');
            self.typed.push_str(&option);
            self.args.push(option.into());
        }
        Ok(())
    }

    fn with_env(mut self, key: &'static str, value: String) -> Self {
        self.env.push((key, value));
        self
    }
}

fn node_package_spec(
    route: InstallRoute,
    name: &'static str,
    tag: &str,
    facts: &Facts,
) -> Result<CommandSpec, Text> {
    let (bin, verb) = match route {
        InstallRoute::Pnpm => ("pnpm", "add"),
        InstallRoute::Bun => ("bun", "add"),
        _ => ("npm", "install"),
    };
    let program = if cfg!(windows) {
        facts
            .executable(&format!("{bin}.cmd"))
            .or_else(|| facts.executable(bin))
    } else {
        facts.executable(bin)
    }
    .ok_or_else(|| text!("Install {tool} on this computer first.", tool = bin))?;
    let mut spec = CommandSpec::new(bin, program, &[verb, "-g", &format!("{name}@{tag}")]);
    if matches!(
        name,
        "@anthropic-ai/claude-code" | "opencode-ai" | "@opencode/cli"
    ) {
        spec.setup = Some((route, name));
    }
    Ok(spec)
}

fn brew_spec(facts: &Facts, args: &[&str]) -> Result<CommandSpec, Text> {
    let brew = facts
        .executable("brew")
        .ok_or_else(|| text!("Install {tool} on this computer first.", tool = "Homebrew"))?;
    Ok(CommandSpec::new("brew", brew, args)
        .with_env("HOMEBREW_NO_AUTO_UPDATE", "1".into())
        .with_env("HOMEBREW_FORCE_API_AUTO_UPDATE", "1".into())
        .with_env("HOMEBREW_API_AUTO_UPDATE_SECS", "0".into()))
}

pub(super) fn install_spec(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    let spec = installer(agent, home, facts)?;
    if spec.setup.is_some() {
        return Ok(spec);
    }
    Ok(spec.typed_as(accounts::install(agent)))
}

fn installer(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    #[cfg(windows)]
    {
        let _ = home;
        return match agent {
            Agent::Copilot => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    "winget",
                    winget,
                    &[
                        "install",
                        "--id",
                        "GitHub.Copilot",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                        "--silent",
                    ],
                ))
            }
            Agent::Opencode => {
                node_package_spec(InstallRoute::Npm, "@opencode/cli", "latest", facts)
            }
            Agent::Claude | Agent::Codex | Agent::Cursor | Agent::Antigravity => {
                let shell = facts
                    .executable("pwsh")
                    .or_else(|| facts.executable("powershell"))
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                Ok(CommandSpec::new(
                    "powershell",
                    shell,
                    &[
                        "-NoProfile",
                        "-NonInteractive",
                        "-ExecutionPolicy",
                        "Bypass",
                        "-Command",
                        accounts::install(agent),
                    ],
                ))
            }
        };
    }
    #[cfg(unix)]
    {
        if facts.executable("curl").is_none() {
            return Err(text!(
                "Install {tool} on this computer first.",
                tool = "curl"
            ));
        }
        let line = accounts::install(agent);
        let mut spec = match facts.executable("bash") {
            Some(bash) => CommandSpec::new("bash", bash, &["-o", "pipefail", "-c", line]),
            None => CommandSpec::new("sh", "/bin/sh", &["-c", line]),
        };
        if agent == Agent::Copilot {
            spec = spec.with_env("PREFIX", home.join(".local").to_string_lossy().into_owned());
        }
        Ok(spec)
    }
}

pub(super) fn update_spec(
    agent: Agent,
    home: &Path,
    facts: &Facts,
    executable: &Path,
    installed: Option<&str>,
) -> Result<CommandSpec, Text> {
    let route = detect_route(executable);
    match UpdateSource::for_agent(agent, route, home, installed) {
        UpdateSource::Claude(tag) => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "claude-code"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "claude-code"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@anthropic-ai/claude-code", tag, facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["update"]))
            }
        },
        UpdateSource::Codex => match route {
            InstallRoute::HomebrewCask => brew_spec(facts, &["upgrade", "--cask", "codex"]),
            InstallRoute::HomebrewFormula => brew_spec(facts, &["upgrade", "codex"]),
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, "@openai/codex", "latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["update"]))
            }
        },
        UpdateSource::Copilot(source) => match source {
            CopilotSource::Package(tag) => node_package_spec(route, "@github/copilot", tag, facts),
            _ if route == InstallRoute::Winget => {
                let winget = facts.executable("winget").ok_or_else(|| {
                    text!("Install {tool} on this computer first.", tool = "winget")
                })?;
                Ok(CommandSpec::new(
                    "winget",
                    winget,
                    &[
                        "upgrade",
                        "--id",
                        "GitHub.Copilot",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                        "--silent",
                    ],
                ))
            }
            _ => Ok(CommandSpec::new(agent.program(), executable, &["update"])),
        },
        UpdateSource::Antigravity => Ok(CommandSpec::new(agent.program(), executable, &["update"])),
        UpdateSource::Cursor => install_spec(Agent::Cursor, home, facts),
        UpdateSource::Opencode(package) => match route {
            InstallRoute::HomebrewCask | InstallRoute::HomebrewFormula => {
                brew_spec(facts, &["upgrade", "opencode"])
            }
            InstallRoute::Npm | InstallRoute::Pnpm | InstallRoute::Bun => {
                node_package_spec(route, package, "latest", facts)
            }
            InstallRoute::Native | InstallRoute::Winget => {
                Ok(CommandSpec::new(agent.program(), executable, &["upgrade"]))
            }
        },
    }
}
