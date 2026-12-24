//! The commands that install an agent or bring it up to date.

use std::path::{Path, PathBuf};

use super::{Current, setup};
use crate::{
    agents::{
        Agent,
        host::{known::Package, shell::Facts},
    },
    text::Text,
};

/// How a program came to this computer, by the folder that holds it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::agents::host) enum Route {
    #[default]
    Native,
    HomebrewCask,
    HomebrewFormula,
    Npm,
    Pnpm,
    Bun,
    Winget,
}

const MARKS: [(&str, Route); 10] = [
    ("/caskroom/", Route::HomebrewCask),
    ("/cellar/", Route::HomebrewFormula),
    ("/linuxbrew/", Route::HomebrewFormula),
    ("/.pnpm/", Route::Pnpm),
    ("/pnpm/", Route::Pnpm),
    ("/.bun/", Route::Bun),
    ("/node_modules/", Route::Npm),
    ("/.npm-global/", Route::Npm),
    ("/appdata/roaming/npm/", Route::Npm),
    ("/winget/", Route::Winget),
];

impl Route {
    pub(super) fn of(program: &Path) -> Self {
        let real = kodosi_os::fs::canonicalize(program).unwrap_or_else(|_| program.to_owned());
        let path = real.to_string_lossy().replace('\\', "/");
        let path = path.to_ascii_lowercase();
        if let Some((_, route)) = MARKS.iter().find(|(mark, _)| path.contains(mark)) {
            return *route;
        }
        // On Windows npm puts scripts beside its packages.
        let packages = real.with_file_name("node_modules");
        let script = path.ends_with(".cmd") || path.ends_with(".ps1");
        if script && packages.is_dir() {
            Self::Npm
        } else {
            Self::Native
        }
    }

    pub(in crate::agents::host) const fn is_package(self) -> bool {
        matches!(self, Self::Npm | Self::Pnpm | Self::Bun)
    }
}

pub(super) struct CommandSpec {
    pub(super) program: PathBuf,
    pub(super) args: Vec<String>,
    pub(super) env: Vec<(&'static str, String)>,
    /// What a person types for it.
    pub(super) typed: String,
}

impl CommandSpec {
    fn new(name: &str, program: PathBuf, args: &[&str]) -> Self {
        Self {
            program,
            args: args.iter().map(ToString::to_string).collect(),
            env: Vec::new(),
            typed: format!("{name} {}", args.join(" ")),
        }
    }
}

fn needed(facts: &Facts, program: &str, name: &str) -> Result<PathBuf, Text> {
    facts
        .executable(program)
        .ok_or_else(|| text!("Install {tool} on this computer first.", tool = name))
}

async fn package_spec(
    route: Route,
    package: &Package,
    now: &Current,
    facts: &Facts,
    agent: Agent,
) -> Result<CommandSpec, Text> {
    let (tool, verb) = match route {
        Route::Pnpm => ("pnpm", "add"),
        Route::Bun => ("bun", "add"),
        _ => ("npm", "install"),
    };
    let script = cfg!(windows).then(|| facts.executable(&format!("{tool}.cmd")));
    let program = script
        .flatten()
        .map_or_else(|| needed(facts, tool, tool), Ok)?;
    let (name, tag) = (package.name)(now);
    let versioned = format!("{name}@{tag}");
    let option = if package.needs_script {
        setup::option(route, &program, name, facts, agent).await?
    } else {
        None
    };
    let mut args = vec![verb, "-g", &versioned];
    args.extend(option.as_deref());
    Ok(CommandSpec::new(tool, program, &args))
}

fn brew(facts: &Facts, args: &[&str]) -> Result<CommandSpec, Text> {
    let mut spec = CommandSpec::new("brew", needed(facts, "brew", "Homebrew")?, args);
    spec.env = [
        ("HOMEBREW_NO_AUTO_UPDATE", "1"),
        ("HOMEBREW_FORCE_API_AUTO_UPDATE", "1"),
        ("HOMEBREW_API_AUTO_UPDATE_SECS", "0"),
    ]
    .map(|(name, value)| (name, value.to_owned()))
    .to_vec();
    Ok(spec)
}

fn winget(facts: &Facts, verb: &str, id: &str) -> Result<CommandSpec, Text> {
    let args = [
        verb,
        "--id",
        id,
        "--accept-package-agreements",
        "--accept-source-agreements",
        "--silent",
    ];
    Ok(CommandSpec::new(
        "winget",
        needed(facts, "winget", "winget")?,
        &args,
    ))
}

/// Runs the line that a person would type, with the tool that it names.
pub(super) async fn install(agent: Agent, home: &Path, facts: &Facts) -> Result<CommandSpec, Text> {
    let known = agent.known();
    let line = known.install;
    if line.starts_with("npm ")
        && let Some(package) = &known.package
    {
        return package_spec(Route::Npm, package, &Current::default(), facts, agent).await;
    }
    let mut spec = if let Some(id) = known.winget.filter(|_| line.starts_with("winget ")) {
        winget(facts, "install", id)?
    } else if cfg!(windows) {
        let shell = facts
            .executable("pwsh")
            .or_else(|| facts.executable("powershell"))
            .unwrap_or_else(|| "powershell.exe".into());
        let quiet = [
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ];
        CommandSpec::new(
            "powershell",
            shell,
            &[&quiet[..], &["-Command", line]].concat(),
        )
    } else {
        needed(facts, "curl", "curl")?;
        match facts.executable("bash") {
            Some(bash) => CommandSpec::new("bash", bash, &["-o", "pipefail", "-c", line]),
            None => CommandSpec::new("sh", "/bin/sh".into(), &["-c", line]),
        }
    };
    if let Some(variable) = known.install_folder.filter(|_| cfg!(unix)) {
        let folder = home.join(".local");
        spec.env = vec![(variable, folder.to_string_lossy().into_owned())];
    }
    line.clone_into(&mut spec.typed);
    Ok(spec)
}

/// Updates an agent the way it came.
pub(super) async fn update(
    agent: Agent,
    home: &Path,
    facts: &Facts,
    now: &Current,
) -> Result<CommandSpec, Text> {
    let known = agent.known();
    let program = facts.executable(agent.program()).ok_or_else(|| {
        text!(
            "{agent} is not installed on this computer.",
            agent = agent.label()
        )
    })?;
    match (now.route, known.brew, &known.package, known.winget) {
        (Route::HomebrewCask, Some(name), ..) => brew(facts, &["upgrade", "--cask", name]),
        (Route::HomebrewFormula, Some(name), ..) => brew(facts, &["upgrade", name]),
        (Route::Winget, _, _, Some(id)) => winget(facts, "upgrade", id),
        (route, _, Some(package), _) if route.is_package() => {
            package_spec(route, package, now, facts, agent).await
        }
        _ => match known.update {
            Some(word) => Ok(CommandSpec::new(agent.program(), program, &[word])),
            None => install(agent, home, facts).await,
        },
    }
}
