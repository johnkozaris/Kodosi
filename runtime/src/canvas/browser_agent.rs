//! The agent-browser process, arguments and public command descriptions.
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};

use shared_browser::{Dialog, DialogKind, Driver, Window};
use uuid::Uuid;

use super::{BrowserDoingKind, CanvasAnswer, cut};
use crate::text::Text;

pub(super) const QUICK_LIMIT: Duration = Duration::from_secs(30);
pub(super) const MOST_OUTPUT: usize = 1024 * 1024;
const MOST_READ: usize = MOST_OUTPUT + 3;
const DAEMON_IDLE_MS: &str = "60000";
const NOT_HERE_FLAGS: &[&str] = &[
    "--cdp",
    "--cdp-headers",
    "--capabilities",
    "--max-sessions",
    "--session",
    "--session-name",
    "--restore",
    "--restore-save",
    "--restore-check-url",
    "--restore-check-text",
    "--restore-check-fn",
    "--profile",
    "--executable-path",
    "--engine",
    "--config",
    "--auto-connect",
    "--namespace",
    "--provider",
    "-p",
    "--headed",
    "--debug",
    "--idle-timeout",
    "--action-policy",
    "--confirm-actions",
    "--confirm-interactive",
    "--no-auto-dialog",
];
/// The engine draws what is visible and nothing else. A longer picture repeats that part.
const FULL_PICTURE: &str = "screenshot --full";
const NOT_HERE_COMMANDS: &[&str] = &[
    "connect",
    "install",
    "upgrade",
    "stream",
    "dashboard",
    "mcp",
    "plugin",
    "plugins",
    "poppy",
    "doctor",
];
const GLOBAL_VALUE_FLAGS: &[&str] = &[
    "--headers",
    "--timeout",
    "--user-agent",
    "--proxy",
    "--proxy-bypass",
    "--args",
    "--color-scheme",
    "--max-output",
    "--allowed-domains",
    "--download-path",
    "--state",
    "--viewport",
    "--device",
    "--geolocation",
    "--timezone",
    "--locale",
    "--media",
    "--extension",
    "--channel",
    "--storage-state",
    "--auth-vault",
    "--encryption-key",
    "--init-script",
    "--enable",
    "--capture",
    "--input-mode",
    "--screenshot-dir",
    "--screenshot-quality",
    "--screenshot-format",
    "--ca-cert",
    "--model",
];
const ACTION_VALUE_FLAGS: &[&str] = &[
    "--selector",
    "-s",
    "--depth",
    "-d",
    "--output",
    "-o",
    "--wait",
    "--domain",
    "--origin",
    "--name",
    "--button",
    "--modifiers",
];
const MISSING_WORD: &str = "Missing arguments for:";
const POWERSHELL_WORDS: &str = "PowerShell drops a word that starts with @ or #. Write a reference without the @ sign, for example e2, and a selector such as \"#name\" in quotes.";

pub(super) struct AgentBrowser {
    binary: PathBuf,
    session: String,
    sockets: PathBuf,
    config: PathBuf,
}

impl AgentBrowser {
    pub(super) fn new(data_root: &Path, binary: PathBuf, id: Uuid) -> Self {
        Self {
            binary,
            session: id.simple().to_string(),
            sockets: sockets(data_root),
            config: data_root.join("browser").join("agent-browser.json"),
        }
    }

    pub(super) async fn forget_pages(&self) {
        let sockets = self.sockets.clone();
        let named = format!("{}.", self.session);
        drop(
            tokio::task::spawn_blocking(move || {
                for file in std::fs::read_dir(sockets).into_iter().flatten().flatten() {
                    if file.file_name().to_string_lossy().starts_with(&named) {
                        drop(std::fs::remove_file(file.path()));
                    }
                }
            })
            .await,
        );
    }

    pub(super) async fn run(
        &self,
        folder: &Path,
        arguments: &[String],
        driver: &Driver,
        limit: Duration,
    ) -> Result<Run, Text> {
        if !self.binary.is_file() {
            return Err(no_agent_browser());
        }
        self.prepare().await?;
        let mut command = agent_browser_command(&self.binary, &self.sockets);
        // CDP credentials go in the environment, since other processes can read a command line.
        command
            .env(
                "AGENT_BROWSER_CDP_HEADERS",
                serde_json::json!({ "Authorization": driver.authorization() }).to_string(),
            )
            .arg("--cdp")
            .arg(driver.address())
            .arg("--session")
            .arg(&self.session)
            .arg("--config")
            .arg(&self.config)
            .args(arguments)
            .current_dir(if folder.is_dir() {
                folder
            } else {
                &self.sockets
            });
        finished(command, limit).await
    }

    async fn prepare(&self) -> Result<(), Text> {
        let config = self.config.clone();
        let sockets = self.sockets.clone();
        tokio::task::spawn_blocking(move || -> std::io::Result<()> {
            kodosi_os::fs::create_private_dir(&sockets)?;
            if let Some(folder) = config.parent() {
                kodosi_os::fs::create_private_dir(folder)?;
            }
            if !config.is_file() {
                kodosi_os::fs::write_private(&config, b"{}\n")?;
            }
            Ok(())
        })
        .await
        .map_err(|_| Text::plain("The browser folder could not be made."))?
        .map_err(|error| Text::plain(format!("The browser folder could not be made: {error}")))
    }
}

pub(super) fn binary() -> PathBuf {
    let name = if cfg!(windows) {
        "agent-browser.exe"
    } else {
        "agent-browser"
    };
    std::env::current_exe()
        .ok()
        .map(|program| kodosi_os::fs::canonicalize(&program).unwrap_or(program))
        .and_then(|program| program.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

fn sockets(data_root: &Path) -> PathBuf {
    #[cfg(unix)]
    if let Ok(folder) = kodosi_os::ipc::private_dir(&crate::local_host::namespace(data_root)) {
        return folder.join("browser");
    }
    data_root.join("browser").join("sockets")
}

pub(super) fn missing(agent_browser: &Path) -> Option<Text> {
    (!agent_browser.is_file()).then(no_agent_browser)
}

fn no_agent_browser() -> Text {
    text!("This Kodosi has no agent-browser for the shared browser.")
}

#[derive(Default)]
pub(super) struct History {
    command_at: Option<Instant>,
    introduced: bool,
}

impl History {
    /// The seconds since a person used the browser, if that was after the last command.
    pub(super) fn since_use(&self, used: Option<Instant>) -> Option<u64> {
        used.filter(|used| self.command_at.is_none_or(|command| *used > command))
            .map(|used| used.elapsed().as_secs())
    }

    pub(super) fn begin(&mut self) {
        self.command_at = Some(Instant::now());
    }

    pub(super) fn format_answer(
        &mut self,
        run: Run,
        session: &str,
        used: Option<u64>,
    ) -> CanvasAnswer {
        let Run {
            output: mut text,
            code,
        } = run;
        if cfg!(windows) && text.starts_with(MISSING_WORD) {
            push_line(&mut text, POWERSHELL_WORDS);
        }
        if code == 0 && !std::mem::replace(&mut self.introduced, true) {
            push_line(
                &mut text,
                &format!(
                    "The browser is on the canvas of {session}. The people in this session see it there and can use it too."
                ),
            );
        }
        if let Some(seconds) = used {
            push_line(
                &mut text,
                &format!(
                    "A person used the browser {seconds} s ago. Take a new snapshot before you use refs."
                ),
            );
        }
        CanvasAnswer::Text { text, code }
    }
}

pub(super) struct Run {
    pub(super) code: i32,
    pub(super) output: String,
}

fn question(dialog: &Dialog) -> &str {
    match dialog.kind {
        DialogKind::Beforeunload => "Leave this page? Changes that someone made are not saved.",
        _ => &dialog.message,
    }
}

/// agent-browser cannot join a page that waits for an answer, so Kodosi answers for an agent whose tool has ended.
pub(super) async fn answer(window: &Window, dialog: Dialog, arguments: &[String]) -> Run {
    let mut words = positional(arguments).skip(1);
    let accept = match words.next() {
        Some("accept") => true,
        Some("dismiss") => false,
        _ => {
            return Run {
                code: 0,
                output: format!("The page asks: \"{}\"", question(&dialog)),
            };
        }
    };
    let text = words.next().filter(|_| accept).map(str::to_owned);
    let answered = window.answer_dialog(dialog.id, accept, text).await;
    Run {
        code: i32::from(!answered),
        output: if answered {
            "✓ Done".to_owned()
        } else {
            "✗ The browser is busy. Try again.".to_owned()
        },
    }
}

/// agent-browser learns of a question only while it is attached to the page, and waits half a minute without it.
pub(super) fn blocked(dialog: &Dialog, command: &str, person: bool) -> CanvasAnswer {
    let words = question(dialog);
    let answer = "`dialog accept` or `dialog dismiss`";
    let text = if person {
        format!(
            "✗ A person is using the page, and it asks them: \"{words}\" Leave the answer to them, then retry `{command}`. Use {answer} only if they ask you to."
        )
    } else {
        format!("✗ The page asks: \"{words}\" Use {answer}, then retry `{command}`.")
    };
    CanvasAnswer::Text { text, code: 1 }
}

pub(super) fn refused_error(refused: &str) -> Text {
    if refused == FULL_PICTURE {
        return Text::plain(
            "A picture of this browser shows what is visible. Scroll and take another one, name an element, or save the whole page with `kodosi browser pdf`.".to_owned(),
        );
    }
    Text::plain(format!(
        "Kodosi runs the browser of this session, so {refused} is not available here. Use the other commands."
    ))
}

pub(super) fn box_arguments(target: &str) -> [String; 4] {
    // get box treats -- as a selector. CSS whitespace keeps a literal selector from becoming a driver flag.
    let selector = if target.starts_with('-') {
        format!(" {target}")
    } else {
        target.to_owned()
    };
    ["--json".into(), "get".into(), "box".into(), selector]
}

fn matches_flag(word: &str, flag: &str) -> bool {
    if word == flag {
        return true;
    }
    if flag.starts_with("--") {
        return word
            .strip_prefix(flag)
            .is_some_and(|rest| rest.starts_with('='));
    }
    if let Some(short) = flag.strip_prefix('-')
        && short.len() == 1
        && let Some(rest) = word.strip_prefix('-')
        && !rest.starts_with('-')
    {
        if rest.starts_with(short) {
            return true;
        }
        let attached_value = matches!(rest.as_bytes().first().copied(), Some(b's' | b'd' | b'o'));
        if !attached_value
            && let Some(group) = rest.split('=').next()
            && group.bytes().all(|byte| byte.is_ascii_alphabetic())
        {
            return group.contains(short);
        }
    }
    false
}

fn positional(arguments: &[String]) -> impl Iterator<Item = &str> {
    let mut rest = arguments.iter().map(String::as_str).peekable();
    let mut literal = false;
    let mut command = false;
    std::iter::from_fn(move || {
        loop {
            let word = rest.next()?;
            if literal || !word.starts_with('-') || (command && word.parse::<i32>().is_ok()) {
                command = true;
                return Some(word);
            }
            if word == "--" {
                literal = true;
            } else if GLOBAL_VALUE_FLAGS.contains(&word)
                || (command && ACTION_VALUE_FLAGS.contains(&word))
            {
                rest.next()?;
            } else if matches!(rest.peek(), Some(&("true" | "false")))
                && matches!(
                    word,
                    "--json"
                        | "--observe"
                        | "--smooth-scrolling"
                        | "--webgpu"
                        | "--no-webmcp"
                        | "--ignore-https-errors"
                        | "--allow-file-access"
                        | "--hide-scrollbars"
                        | "--no-auto-connect"
                        | "--pin-tab"
                        | "--no-pin-tab"
                        | "--no-ca-cert"
                        | "--use-system-ca"
                        | "--annotate"
                        | "--content-boundaries"
                        | "--relaunch"
                        | "-v"
                        | "--verbose"
                        | "-q"
                        | "--quiet"
                        | "--offline"
                        | "--quick"
                        | "--fix"
                )
            {
                rest.next();
            }
        }
    })
}

pub(super) fn refused(arguments: &[String]) -> Option<&str> {
    let subcommand = positional(arguments).next();
    let closing = matches!(subcommand, Some("close" | "quit" | "exit"));
    for word in arguments.iter().take_while(|word| *word != "--") {
        if let Some(flag) = NOT_HERE_FLAGS
            .iter()
            .copied()
            .find(|flag| matches_flag(word, flag))
        {
            return Some(flag);
        }
        if subcommand == Some("screenshot")
            && (matches_flag(word, "--full") || matches_flag(word, "-f"))
        {
            return Some(FULL_PICTURE);
        }
        if closing
            && (matches_flag(word, "--all")
                || word == "-a"
                || word.starts_with("-a=")
                || (word.starts_with('-') && !word.starts_with("--") && word[1..].contains('a')))
        {
            return Some(word.as_str());
        }
    }
    subcommand.filter(|command| NOT_HERE_COMMANDS.contains(command))
}

fn asked(arguments: &[String]) -> &str {
    positional(arguments).next().unwrap_or_default()
}

pub(super) fn is_highlight(arguments: &[String]) -> bool {
    asked(arguments) == "highlight"
}

pub(crate) fn answers_alone(arguments: &[String]) -> bool {
    if refused(arguments).is_some() {
        return false;
    }
    arguments.is_empty()
        || matches!(asked(arguments), "help" | "skills")
        || arguments
            .iter()
            .take_while(|word| *word != "--")
            .any(|word| matches!(word.as_str(), "--help" | "-h" | "--version" | "-V"))
}

pub(crate) async fn answer_alone(
    data_root: &Path,
    arguments: &[String],
) -> Result<(String, i32), Text> {
    if let Some(refused) = refused(arguments) {
        return Err(refused_error(refused));
    }
    let asked = asked(arguments);
    if asked == "skills" {
        return Ok((crate::agents::CANVAS_SKILL.to_owned(), 0));
    }
    let binary = binary();
    if !binary.is_file() {
        return Err(no_agent_browser());
    }
    let mut command = agent_browser_command(&binary, &sockets(data_root));
    if asked == "help" {
        command
            .args(arguments.iter().filter(|word| *word != "help"))
            .arg("--help");
    } else {
        command.args(arguments);
    }
    let run = finished(command, QUICK_LIMIT).await?;
    if arguments
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| matches!(word.as_str(), "--version" | "-V"))
    {
        return Ok((run.output, run.code));
    }
    Ok((
        format!("{}\n\n{}", help_in_kodosi(), run.output.trim_start()),
        run.code,
    ))
}

fn help_in_kodosi() -> String {
    let all = NOT_HERE_FLAGS
        .iter()
        .chain(NOT_HERE_COMMANDS.iter())
        .chain(&[FULL_PICTURE])
        .copied()
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "In Kodosi:\n\
         - Write `kodosi browser` where this help writes `agent-browser`.\n\
         - `kodosi browser skills` gives Kodosi's guide to this browser, as `kodosi skill canvas` does.\n\
         - Kodosi runs the browser of this session, so these are not available here: {all}, close --all."
    )
}

async fn read_most(
    pipe: Option<impl tokio::io::AsyncRead + Unpin>,
) -> std::io::Result<(Vec<u8>, bool)> {
    use tokio::io::AsyncReadExt as _;

    let mut kept = Vec::new();
    let Some(mut pipe) = pipe else {
        return Ok((kept, false));
    };
    (&mut pipe)
        .take(MOST_READ as u64)
        .read_to_end(&mut kept)
        .await?;
    let rest = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
    Ok((kept, rest > 0))
}

pub(super) async fn finished(
    mut command: tokio::process::Command,
    limit: Duration,
) -> Result<Run, Text> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| Text::plain(format!("agent-browser did not start: {error}")))?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    let (status, (output, output_cut), (errors, errors_cut)) = tokio::time::timeout(limit, async {
        tokio::try_join!(child.wait(), read_most(stdout), read_most(stderr))
    })
    .await
    .map_err(|_| {
        Text::plain(format!(
            "agent-browser did not answer in {} s.",
            limit.as_secs()
        ))
    })?
    .map_err(|error| Text::plain(format!("agent-browser failed: {error}")))?;
    let mut text = String::from_utf8_lossy_owned(output);
    let errors = String::from_utf8_lossy(&errors);
    if !errors.trim().is_empty() {
        push_line(&mut text, errors.trim_end());
    }
    if output_cut || errors_cut || text.len() > MOST_OUTPUT {
        text.truncate(text.floor_char_boundary(MOST_OUTPUT));
        text.push_str("\n…");
    }
    Ok(Run {
        code: status.code().unwrap_or(1),
        output: text.trim_end().to_owned(),
    })
}

fn agent_browser_command(binary: &Path, sockets: &Path) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(binary);
    for (variable, _) in std::env::vars_os() {
        if variable.to_string_lossy().starts_with("AGENT_BROWSER_") {
            command.env_remove(variable);
        }
    }
    command
        .env("AGENT_BROWSER_SOCKET_DIR", sockets)
        .env("AGENT_BROWSER_IDLE_TIMEOUT_MS", DAEMON_IDLE_MS)
        .env("AGENT_BROWSER_NO_VERSION_CHECK", "1")
        // Without this it accepts every alert and every page that asks to stay, also when a person closes that page.
        .env("AGENT_BROWSER_NO_AUTO_DIALOG", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    kodosi_os::process::without_terminal(command.as_std_mut());
    command
}

pub(crate) struct BrowserCommand<'a> {
    pub(super) name: &'a str,
    pub(super) operand: Option<&'a str>,
    pub(super) doing: Option<(BrowserDoingKind, Option<&'a str>)>,
}

impl<'a> BrowserCommand<'a> {
    pub(crate) fn parse(arguments: &'a [String]) -> Self {
        use BrowserDoingKind::{Click, Open, Other, Read, Scroll, Type, Wait};

        let mut rest = positional(arguments);
        let name = rest.next().unwrap_or_default();
        let operand = rest.next();
        let doing = match name {
            "open" | "goto" | "navigate" | "back" | "forward" | "reload" => Some((Open, None)),
            "tab" if operand.is_none() => Some((Read, None)),
            "tab" => Some((Open, None)),
            "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select" | "drag"
            | "upload" | "tap" => Some((Click, operand)),
            "fill" | "type" => Some((Type, operand)),
            "press" | "key" | "keyboard" | "keydown" | "keyup" => Some((Type, None)),
            "scrollintoview" => Some((Scroll, operand)),
            "scroll" | "swipe" => Some((Scroll, None)),
            "find" => {
                let action = rest.nth(if operand == Some("nth") { 2 } else { 1 });
                let kind = match action {
                    Some("fill" | "type" | "press") => Type,
                    None
                    | Some(
                        "click" | "dblclick" | "check" | "uncheck" | "hover" | "focus" | "select"
                        | "clear" | "drag" | "upload" | "tap",
                    ) => Click,
                    _ => Read,
                };
                Some((kind, None))
            }
            "snapshot" | "get" | "is" | "screenshot" | "console" | "errors" | "pdf" => {
                Some((Read, None))
            }
            "wait" => Some((Wait, None)),
            "" | "session" | "close" => None,
            _ => Some((Other, None)),
        };
        Self {
            name,
            operand,
            doing,
        }
    }

    /// Whether the command needs an answer to the page's question first.
    pub(super) fn needs_page(&self) -> bool {
        !matches!(self.name, "" | "close" | "dialog" | "session" | "tab")
    }

    pub(super) fn acting(&self) -> bool {
        self.doing.is_some_and(|(kind, _)| {
            !matches!(kind, BrowserDoingKind::Read | BrowserDoingKind::Wait)
        })
    }

    pub(crate) fn opened(&self) -> Option<String> {
        if !matches!(self.name, "open" | "goto" | "navigate") {
            return None;
        }
        let address = url::Url::parse(self.operand?).ok()?;
        matches!(address.scheme(), "http" | "https").then(|| address.origin().ascii_serialization())
    }

    /// Only expose the site or a numbered element. Even a selector or a batch can contain secrets.
    pub(crate) fn words(&self) -> String {
        if let Some(site) = self.opened() {
            return cut(&format!("{} {site}", self.name), 80);
        }
        if (self.name == "highlight"
            || matches!(
                self.doing,
                Some((BrowserDoingKind::Click | BrowserDoingKind::Scroll, Some(_)))
            ))
            && let Some(target) = self.operand
            && let Some(number) = target
                .strip_prefix("@e")
                .or_else(|| target.strip_prefix('e'))
            && !number.is_empty()
            && number.len() <= 10
            && number.bytes().all(|n| n.is_ascii_digit())
        {
            return format!("{} {target}", self.name);
        }
        cut(self.name, 80)
    }
}

fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
}

pub(super) async fn close_left(data_root: &Path) {
    let sockets = sockets(data_root);
    drop(tokio::task::spawn_blocking(move || std::fs::remove_dir_all(sockets)).await);
}
